//! The Parquet files a layer is made of, and how they are written.
//!
//! ```text
//! base rows    _row: u32   key: string   data: string (the item as JSON)
//!              sorted by key; _row counts from 0 in that order
//! base terms   term: string   row: u32   weight: u8
//!              sorted by term, then row
//! delta rows   key: string   data: string or null (null: the item is removed)
//!              base_row: u32 or null (the item's _row in the base, if it is there)
//! ```
//!
//! Items are kept as JSON in one column so that showing a search result is
//! one small read per item, whatever its columns. Pages are kept small, and
//! carry their own statistics, so a reader that wants item 51,234 or the
//! word "jazz" fetches a few kilobytes around it and not the row group.

use std::sync::Arc;

use datafusion::arrow::array::{ArrayRef, RecordBatch, StringArray, UInt8Array, UInt32Array};
use datafusion::arrow::datatypes::{DataType, Field, Schema};
use parquet::arrow::ArrowWriter;
use parquet::basic::{Compression, Encoding, ZstdLevel};
use parquet::file::properties::{EnabledStatistics, WriterProperties};
use parquet::schema::types::ColumnPath;

use crate::descriptor::Descriptor;
use crate::{Item, Result, tokens};

/// One item of a delta layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Delta {
    pub key: String,
    /// The item as it now is, or `None` if it is removed.
    pub data: Option<Item>,
    pub base_row: Option<u32>,
}

pub struct Base {
    pub rows: Vec<u8>,
    pub terms: Vec<u8>,
    pub items: usize,
    pub postings: usize,
}

/// No dictionaries: a reader after one page would have to fetch the whole
/// dictionary first, which for a column of distinct words is most of it.
/// Sorted strings and counting numbers pack well as differences instead.
fn properties(
    rows_per_page: usize,
    rows_per_group: usize,
    columns: &[(&str, bool)],
) -> Result<WriterProperties> {
    let mut builder = WriterProperties::builder().set_dictionary_enabled(false);
    for (column, text) in columns {
        let encoding = if *text {
            Encoding::DELTA_BYTE_ARRAY
        } else {
            Encoding::DELTA_BINARY_PACKED
        };
        builder = builder.set_column_encoding(ColumnPath::from(*column), encoding);
    }
    Ok(builder
        .set_compression(Compression::ZSTD(ZstdLevel::try_new(3)?))
        .set_statistics_enabled(EnabledStatistics::Page)
        .set_data_page_row_count_limit(rows_per_page)
        // The page limit is only looked at between batches.
        .set_write_batch_size(rows_per_page)
        .set_max_row_group_row_count(Some(rows_per_group))
        .build())
}

fn write(columns: Vec<(&str, ArrayRef, bool)>, properties: WriterProperties) -> Result<Vec<u8>> {
    let fields: Vec<Field> = columns
        .iter()
        .map(|(name, array, nullable)| Field::new(*name, array.data_type().clone(), *nullable))
        .collect();
    let schema = Arc::new(Schema::new(fields));
    let arrays = columns.into_iter().map(|(_, array, _)| array).collect();
    let batch = RecordBatch::try_new(schema.clone(), arrays)?;
    let mut out = Vec::new();
    let mut writer = ArrowWriter::try_new(&mut out, schema, Some(properties))?;
    writer.write(&batch)?;
    writer.close()?;
    Ok(out)
}

/// An item's key: the value of the key column, which must be a string.
pub fn key_of(item: &Item, descriptor: &Descriptor) -> Result<String> {
    match item.get(&descriptor.key) {
        Some(serde_json::Value::String(key)) if !key.is_empty() => Ok(key.clone()),
        _ => Err(format!(
            "an item without a string in its key column, {}",
            descriptor.key
        )
        .into()),
    }
}

/// The base layer's two files for these items.
pub fn write_base(descriptor: &Descriptor, items: Vec<Item>) -> Result<Base> {
    let mut keyed = Vec::with_capacity(items.len());
    for item in items {
        keyed.push((key_of(&item, descriptor)?, item));
    }
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(pair) = keyed.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!("two items share the key {}", pair[0].0).into());
    }
    let searched: Vec<(&str, u8)> = descriptor.searched().collect();
    let mut postings: Vec<(String, u32, u8)> = Vec::new();
    for (row, (_, item)) in keyed.iter().enumerate() {
        let words = tokens::of_item(item, &searched);
        postings.extend(
            words
                .into_iter()
                .map(|(word, weight)| (word, row as u32, weight)),
        );
    }
    postings.sort();

    let rows = write(
        vec![
            (
                "_row",
                Arc::new(UInt32Array::from_iter_values(0..keyed.len() as u32)),
                false,
            ),
            (
                "key",
                Arc::new(StringArray::from_iter_values(keyed.iter().map(|(k, _)| k))),
                false,
            ),
            (
                "data",
                Arc::new(StringArray::from_iter_values(
                    keyed
                        .iter()
                        .map(|(_, item)| serde_json::to_string(item).unwrap()),
                )),
                false,
            ),
        ],
        properties(
            64,
            1 << 16,
            &[("_row", false), ("key", true), ("data", true)],
        )?,
    )?;
    let terms = write(
        vec![
            (
                "term",
                Arc::new(StringArray::from_iter_values(postings.iter().map(|p| &p.0))),
                false,
            ),
            (
                "row",
                Arc::new(UInt32Array::from_iter_values(postings.iter().map(|p| p.1))),
                false,
            ),
            (
                "weight",
                Arc::new(UInt8Array::from_iter_values(postings.iter().map(|p| p.2))),
                false,
            ),
        ],
        properties(
            2048,
            1 << 20,
            &[("term", true), ("row", false), ("weight", false)],
        )?,
    )?;
    Ok(Base {
        rows,
        terms,
        items: keyed.len(),
        postings: postings.len(),
    })
}

/// A delta layer's file.
pub fn write_delta(deltas: &[Delta]) -> Result<Vec<u8>> {
    let data: StringArray = deltas
        .iter()
        .map(|d| {
            d.data
                .as_ref()
                .map(|item| serde_json::to_string(item).unwrap())
        })
        .collect();
    write(
        vec![
            (
                "key",
                Arc::new(StringArray::from_iter_values(deltas.iter().map(|d| &d.key))),
                false,
            ),
            ("data", Arc::new(data), true),
            (
                "base_row",
                Arc::new(deltas.iter().map(|d| d.base_row).collect::<UInt32Array>()),
                true,
            ),
        ],
        properties(
            1024,
            1 << 20,
            &[("key", true), ("data", true), ("base_row", false)],
        )?,
    )
}

/// The types above, for readers that must name them.
pub fn utf8() -> DataType {
    DataType::Utf8
}

/// Reads a delta layer's file back: what [`write_delta`] wrote.
pub fn read_delta(file: bytes::Bytes) -> Result<Vec<Delta>> {
    use datafusion::arrow::array::{Array, StringArray, UInt32Array};
    use datafusion::arrow::compute::cast;
    use datafusion::arrow::datatypes::DataType;
    use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

    let mut deltas = Vec::new();
    for batch in ParquetRecordBatchReaderBuilder::try_new(file)?.build()? {
        let batch = batch?;
        let column = |name: &str, kind: &DataType| -> Result<_> {
            let found = batch
                .column_by_name(name)
                .ok_or_else(|| format!("a layer without a {name} column"))?;
            Ok(cast(found, kind)?)
        };
        let (keys, data, rows) = (
            column("key", &DataType::Utf8)?,
            column("data", &DataType::Utf8)?,
            column("base_row", &DataType::UInt32)?,
        );
        let keys = keys.as_any().downcast_ref::<StringArray>().unwrap();
        let data = data.as_any().downcast_ref::<StringArray>().unwrap();
        let rows = rows.as_any().downcast_ref::<UInt32Array>().unwrap();
        for i in 0..batch.num_rows() {
            deltas.push(Delta {
                key: keys.value(i).to_string(),
                data: match data.is_null(i) {
                    true => None,
                    false => Some(serde_json::from_str(data.value(i))?),
                },
                base_row: (!rows.is_null(i)).then(|| rows.value(i)),
            });
        }
    }
    Ok(deltas)
}
