//! An index, open for searching and editing.

use datafusion::arrow::array::{Array, RecordBatch, StringArray, UInt32Array, UInt64Array};
use datafusion::arrow::compute::cast;
use datafusion::arrow::datatypes::DataType;
use datafusion::prelude::{ParquetReadOptions, SessionContext};

use crate::descriptor::Descriptor;
use crate::files::Delta;
use crate::overlay::Overlay;
use crate::patch::Patch;
use crate::tokens::{self, Wanted};
use crate::{Item, Result};

/// One search result.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub key: String,
    pub item: Item,
    pub score: u32,
    /// The layer the item's current version is in (0: the base).
    pub layer: usize,
}

/// Cloning one is cheap next to opening one: the base is shared, and only
/// what the layers changed is copied.
#[derive(Clone)]
pub struct Index {
    ctx: SessionContext,
    root: String,
    descriptor: Descriptor,
    overlay: Overlay,
    rows: String,
    terms: String,
}

fn strings(batch: &RecordBatch, column: usize) -> Result<StringArray> {
    let array = cast(batch.column(column), &DataType::Utf8)?;
    Ok(array
        .as_any()
        .downcast_ref::<StringArray>()
        .unwrap()
        .clone())
}

fn numbers(batch: &RecordBatch, column: usize) -> Result<UInt32Array> {
    let array = cast(batch.column(column), &DataType::UInt32)?;
    Ok(array
        .as_any()
        .downcast_ref::<UInt32Array>()
        .unwrap()
        .clone())
}

fn item(text: &str) -> Result<Item> {
    Ok(serde_json::from_str(text)?)
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

impl Index {
    /// Opens an index whose files are under `root` (a URL ending in `/`
    /// that `ctx` can read), with the delta layers `enabled` says: one flag
    /// per layer after the base, missing ones counting as on.
    pub async fn open(
        ctx: SessionContext,
        root: &str,
        descriptor: Descriptor,
        enabled: &[bool],
    ) -> Result<Index> {
        let base = descriptor.layers.first().ok_or("an index with no layers")?;
        let terms = base
            .terms
            .as_ref()
            .ok_or("the base layer has no term index")?;
        let (rows_table, terms_table) = ("ptl_rows".to_string(), "ptl_terms".to_string());
        for (table, path) in [(&rows_table, &base.rows), (&terms_table, terms)] {
            let _ = ctx.deregister_table(table.as_str());
            ctx.register_parquet(
                table.as_str(),
                format!("{root}{path}"),
                ParquetReadOptions::default(),
            )
            .await?;
        }
        let index = Index {
            ctx,
            root: root.to_string(),
            descriptor,
            overlay: Overlay::default(),
            rows: rows_table,
            terms: terms_table,
        };
        index.with_layers(enabled).await
    }

    /// The same index with other delta layers enabled. The base is not
    /// opened again, and searches of `self` go on working meanwhile.
    pub async fn with_layers(&self, enabled: &[bool]) -> Result<Index> {
        let mut index = Index {
            ctx: self.ctx.clone(),
            root: self.root.clone(),
            descriptor: self.descriptor.clone(),
            overlay: Overlay::default(),
            rows: self.rows.clone(),
            terms: self.terms.clone(),
        };
        for n in 1..index.descriptor.layers.len() {
            if enabled.get(n - 1).copied().unwrap_or(true) {
                let url = format!("{}{}", index.root, index.descriptor.layers[n].rows);
                let deltas = index.read_delta(&url).await?;
                index.apply(n, deltas);
            }
        }
        Ok(index)
    }

    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    pub fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    async fn read_delta(&self, url: &str) -> Result<Vec<Delta>> {
        let frame = self
            .ctx
            .read_parquet(url, ParquetReadOptions::default())
            .await?;
        let batches = frame
            .select_columns(&["key", "data", "base_row"])?
            .collect()
            .await?;
        let mut deltas = Vec::new();
        for batch in &batches {
            let (keys, data, rows) = (strings(batch, 0)?, strings(batch, 1)?, numbers(batch, 2)?);
            for i in 0..batch.num_rows() {
                deltas.push(Delta {
                    key: keys.value(i).to_string(),
                    data: if data.is_null(i) {
                        None
                    } else {
                        Some(item(data.value(i))?)
                    },
                    base_row: (!rows.is_null(i)).then(|| rows.value(i)),
                });
            }
        }
        Ok(deltas)
    }

    /// Lays edits over the index as layer `layer`: its own layers' numbers
    /// for those read from it, one past them for edits not yet published.
    pub fn apply(&mut self, layer: usize, deltas: Vec<Delta>) {
        let searched: Vec<(&str, u8)> = self.descriptor.searched().collect();
        self.overlay.apply(layer, deltas, &searched);
    }

    /// The number a layer of edits not yet published goes by.
    pub fn pending_layer(&self) -> usize {
        self.descriptor.layers.len()
    }

    async fn base_search(&self, wanted: &[Wanted], limit: usize) -> Result<Vec<(u32, u32)>> {
        // Each wanted word's items, then the items that have them all. The
        // words hold only letters and digits, so they are safe to quote.
        let parts: Vec<String> = wanted
            .iter()
            .map(|want| {
                format!(
                    "select row, max(weight) as weight from {} where term >= {} and term < {} group by row",
                    self.terms,
                    quoted(&want.word),
                    quoted(&want.end()),
                )
            })
            .collect();
        let sql = format!(
            "select row, sum(weight) as score from ({}) group by row having count(*) = {} \
             order by score desc, row limit {limit}",
            parts.join(" union all "),
            wanted.len(),
        );
        let mut found = Vec::new();
        for batch in self.ctx.sql(&sql).await?.collect().await? {
            let rows = numbers(&batch, 0)?;
            let scores = cast(batch.column(1), &DataType::UInt64)?;
            let scores = scores.as_any().downcast_ref::<UInt64Array>().unwrap();
            found.extend((0..batch.num_rows()).map(|i| (rows.value(i), scores.value(i) as u32)));
        }
        Ok(found)
    }

    /// The base's items that meet any of `conditions`, each of which is
    /// looked for on its own.
    async fn base_items(&self, conditions: &[String]) -> Result<Vec<(u32, String, Item)>> {
        let scans: Vec<String> = conditions
            .iter()
            .map(|condition| {
                format!(
                    "select _row, key, data from {} where {condition}",
                    self.rows
                )
            })
            .collect();
        let sql = scans.join(" union all ");
        let mut found = Vec::new();
        for batch in self.ctx.sql(&sql).await?.collect().await? {
            let (rows, keys, data) = (
                numbers(&batch, 0)?,
                strings(&batch, 1)?,
                strings(&batch, 2)?,
            );
            for i in 0..batch.num_rows() {
                found.push((
                    rows.value(i),
                    keys.value(i).to_string(),
                    item(data.value(i))?,
                ));
            }
        }
        Ok(found)
    }

    /// The best `limit` items that have every word of `text`.
    pub async fn search(&self, text: &str, limit: usize) -> Result<Vec<Hit>> {
        let wanted = tokens::query(text);
        if wanted.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        // The base may answer with items the overlay hides; ask for enough
        // that hiding them can't leave the answer short.
        let from_base = self
            .base_search(&wanted, limit + self.overlay.masked())
            .await?;
        enum Found {
            Base(u32),
            Overlay(String),
        }
        // Equal scores go in the base's order. An item a layer changed
        // keeps its place there; one a layer added comes after.
        let mut ranked: Vec<(u32, u32, Found)> = from_base
            .into_iter()
            .filter(|(row, _)| !self.overlay.masks(*row))
            .map(|(row, score)| (score, row, Found::Base(row)))
            .collect();
        ranked.extend(
            self.overlay
                .search(&wanted)
                .into_iter()
                .map(|(key, score)| {
                    let place = self.overlay.get(&key).and_then(|entry| entry.base_row);
                    (score, place.unwrap_or(u32::MAX), Found::Overlay(key))
                }),
        );
        ranked.sort_by_key(|found| (std::cmp::Reverse(found.0), found.1));
        ranked.truncate(limit);

        let wanted_rows: Vec<String> = ranked
            .iter()
            .filter_map(|(_, _, found)| match found {
                Found::Base(row) => Some(row.to_string()),
                Found::Overlay(_) => None,
            })
            .collect();
        let mut fetched = std::collections::HashMap::new();
        if !wanted_rows.is_empty() {
            // In short lists, each its own scan: DataFusion gives up
            // choosing pages by a list of more than 20 values and reads
            // the whole file instead (and joins lists that are or'ed).
            let lists: Vec<String> = wanted_rows
                .chunks(16)
                .map(|rows| format!("_row in ({})", rows.join(",")))
                .collect();
            for (row, key, item) in self.base_items(&lists).await? {
                fetched.insert(row, (key, item));
            }
        }
        let mut hits = Vec::new();
        for (score, _, found) in ranked {
            match found {
                Found::Base(row) => {
                    let (key, item) = fetched
                        .remove(&row)
                        .ok_or("the term index names an item the base lacks")?;
                    hits.push(Hit {
                        key,
                        item,
                        score,
                        layer: 0,
                    });
                }
                Found::Overlay(key) => {
                    let entry = self.overlay.get(&key).unwrap();
                    let item = entry.data.clone().unwrap();
                    hits.push(Hit {
                        key,
                        item,
                        score,
                        layer: entry.layer,
                    });
                }
            }
        }
        Ok(hits)
    }

    /// An item as it now stands, with its number in the base if it has one.
    pub async fn lookup(&self, key: &str) -> Result<(Option<Item>, Option<u32>)> {
        if let Some(entry) = self.overlay.get(key) {
            return Ok((entry.data.clone(), entry.base_row));
        }
        let found = self.base_items(&[format!("key = {}", quoted(key))]).await?;
        Ok(match found.into_iter().next() {
            Some((row, _, item)) => (Some(item), Some(row)),
            None => (None, None),
        })
    }

    pub async fn get(&self, key: &str) -> Result<Option<Item>> {
        Ok(self.lookup(key).await?.0)
    }

    /// Turns a patch into a delta layer for this index as it now stands.
    /// Also returns where the patch's `was` disagrees with the index: the
    /// edits are made all the same, and these are for a person to look at.
    pub async fn resolve(&self, patch: &Patch) -> Result<(Vec<Delta>, Vec<String>)> {
        let mut deltas: Vec<Delta> = Vec::new();
        let mut conflicts = Vec::new();
        for op in &patch.ops {
            // An earlier line of the same patch may have touched the item.
            let earlier = deltas.iter().rposition(|d| d.key == op.key);
            let (current, base_row) = match earlier {
                Some(at) => (deltas[at].data.clone(), deltas[at].base_row),
                None => self.lookup(&op.key).await?,
            };
            for (column, seen) in op.was.iter().flatten() {
                let now = current.as_ref().and_then(|item| item.get(column));
                if now.unwrap_or(&serde_json::Value::Null) != seen {
                    conflicts.push(format!(
                        "{}: {column} was {seen} when edited and is now {}",
                        op.key,
                        now.unwrap_or(&serde_json::Value::Null)
                    ));
                }
            }
            let data = match &op.set {
                None => None,
                Some(set) => {
                    let mut item = current.unwrap_or_default();
                    item.extend(set.clone());
                    item.insert(self.descriptor.key.clone(), op.key.clone().into());
                    Some(item)
                }
            };
            if let Some(at) = earlier {
                deltas.remove(at);
            }
            deltas.push(Delta {
                key: op.key.clone(),
                data,
                base_row,
            });
        }
        Ok((deltas, conflicts))
    }
}
