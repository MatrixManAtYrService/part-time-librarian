//! `library.json`: what an index is made of.
//!
//! ```json
//! {
//!   "ptl": 1,
//!   "title": "Radio stations",
//!   "key": "stationuuid",
//!   "columns": [
//!     { "name": "name", "search": 3, "edit": true },
//!     { "name": "tags", "search": 2, "edit": true },
//!     { "name": "url_stream" }
//!   ],
//!   "layers": [
//!     { "id": "0000", "rows": "layers/0000/rows.parquet", "terms": "layers/0000/terms.parquet" },
//!     { "id": "0001", "rows": "layers/0001/rows.parquet", "title": "Dead streams removed" }
//!   ],
//!   "view": [
//!     { "module": "title", "column": "name" },
//!     { "module": "audio", "column": "url_stream" },
//!     { "module": "link", "column": "url_homepage" }
//!   ]
//! }
//! ```
//!
//! An index holds data and nothing that runs. How an item is shown is said
//! by `view`: a list of modules that are part of the page, by name, each
//! with its settings. A page that lacks a module an index names shows the
//! item's columns plainly instead.

use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
/// Where the descriptor sits in a snapshot.
pub const PATH: &str = "library.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Descriptor {
    pub ptl: u32,
    pub title: String,
    /// The column that names an item. Its values are strings, and unique.
    pub key: String,
    pub columns: Vec<Column>,
    /// The base layer, then deltas, oldest first.
    #[serde(default)]
    pub layers: Vec<Layer>,
    /// How an item is shown: the page's modules to use, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub view: Vec<ViewPart>,
}

/// One of the page's modules, and its settings (which column it shows, and
/// whatever else that module takes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewPart {
    pub module: String,
    #[serde(flatten)]
    pub settings: crate::Item,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    /// How much a search word found in this column counts; 0 (the default)
    /// leaves the column out of search.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub search: u8,
    /// Whether the page offers to edit it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub edit: bool,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Layer {
    pub id: String,
    /// The layer's items, as a path in the snapshot.
    pub rows: String,
    /// The term index. Only the base layer has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terms: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
}

impl Descriptor {
    pub fn from_json(text: &str) -> crate::Result<Descriptor> {
        let descriptor: Descriptor = serde_json::from_str(text)?;
        if descriptor.ptl != VERSION {
            return Err(format!(
                "a version {} index; this reads version {VERSION}",
                descriptor.ptl
            )
            .into());
        }
        Ok(descriptor)
    }

    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap();
        text.push('\n');
        text
    }

    /// The searched columns and what each counts.
    pub fn searched(&self) -> impl Iterator<Item = (&str, u8)> {
        self.columns
            .iter()
            .filter(|c| c.search > 0)
            .map(|c| (c.name.as_str(), c.search))
    }
}
