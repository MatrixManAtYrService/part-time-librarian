//! The index format.
//!
//! An index is one table of items, each a JSON object with a unique key,
//! stored as a stack of layers:
//!
//! - The **base layer** holds every item, sorted by key and numbered in that
//!   order, in one Parquet file, and beside it a **term index**: for every
//!   word of every searchable column, the numbers of the items it appears
//!   in, sorted by word. A search reads only the parts of the term index
//!   near its words, then only the items it found.
//! - Each **delta layer** is a small Parquet file of items that replace, add
//!   to or remove what is below: an edit. Deltas are read whole and held in
//!   memory (see [`overlay`]); a search consults them directly and uses
//!   them to mask what they replace in the base.
//!
//! A [`descriptor`] file lists the layers and says which columns are
//! searched and which may be edited. A [`patch`] is an edit as a person or
//! an agent writes it, before it is resolved against an index into a delta.
//!
//! Nothing here opens a file or a socket: reading goes through a DataFusion
//! context the caller has pointed at the files, so the same code runs over
//! a peer swarm in a browser and over a folder on disk.

pub mod descriptor;
pub mod files;
pub mod index;
pub mod overlay;
pub mod patch;
pub mod tokens;

/// An item: a JSON object.
pub type Item = serde_json::Map<String, serde_json::Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

macro_rules! error_from {
    ($($from:ty),*) => {$(
        impl From<$from> for Error {
            fn from(e: $from) -> Self {
                Error(e.to_string())
            }
        }
    )*};
}
error_from!(
    datafusion::error::DataFusionError,
    datafusion::arrow::error::ArrowError,
    parquet::errors::ParquetError,
    serde_json::Error,
    String,
    &str
);

pub type Result<T> = std::result::Result<T, Error>;
