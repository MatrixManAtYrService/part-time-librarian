//! A patch: edits as a person or an agent writes them, one JSON object per
//! line, small enough to read and to send.
//!
//! ```text
//! {"ptl_patch":1,"base":"<snapshot id>","title":"Dead streams","author":"sam"}
//! {"key":"9605d694…","set":{"tags":"education,student radio"},"was":{"tags":""}}
//! {"key":"c8b94828…","delete":true}
//! {"key":"my-new-station","set":{"name":"…","url_stream":"…"}}
//! ```
//!
//! `set` changes the named columns of an item, or makes the item if there
//! is none. `was` records what the editor saw, so that applying the patch
//! to an index that has since changed can say where they disagree.
//!
//! A patch names keys, not positions, so it applies to any version of an
//! index. Resolving it against one (see [`crate::index::Index::resolve`])
//! gives a delta layer, which belongs to that version.

use serde::{Deserialize, Serialize};

use crate::{Item, Result};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Header {
    pub ptl_patch: u32,
    /// The snapshot the edits were made on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Op {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<Item>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Item>,
    /// Who made the edit: a person at the page, or an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Patch {
    pub header: Header,
    pub ops: Vec<Op>,
}

impl Patch {
    pub fn parse(text: &str) -> Result<Patch> {
        let mut lines = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty());
        let (_, first) = lines.next().ok_or("an empty patch")?;
        let header: Header = serde_json::from_str(first)
            .map_err(|e| format!("line 1 is not a patch header: {e}"))?;
        if header.ptl_patch != VERSION {
            return Err(
                format!("a version {} patch; this reads {VERSION}", header.ptl_patch).into(),
            );
        }
        let mut ops = Vec::new();
        for (n, line) in lines {
            let op: Op = serde_json::from_str(line).map_err(|e| format!("line {}: {e}", n + 1))?;
            if op.delete == op.set.is_some() {
                return Err(format!("line {}: needs exactly one of set and delete", n + 1).into());
            }
            ops.push(op);
        }
        Ok(Patch { header, ops })
    }

    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string(&self.header).unwrap();
        text.push('\n');
        for op in &self.ops {
            text.push_str(&serde_json::to_string(op).unwrap());
            text.push('\n');
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_survives_being_written_and_read() {
        let text = concat!(
            r#"{"ptl_patch":1,"title":"Tidy"}"#,
            "\n",
            r#"{"key":"a","set":{"tags":"jazz"},"was":{"tags":""}}"#,
            "\n\n",
            r#"{"key":"b","delete":true}"#,
            "\n"
        );
        let patch = Patch::parse(text).unwrap();
        assert_eq!(patch.ops.len(), 2);
        assert!(patch.ops[1].delete);
        assert_eq!(Patch::parse(&patch.to_text()).unwrap(), patch);
    }

    #[test]
    fn a_line_that_is_not_an_edit_is_refused_by_number() {
        let bad = "{\"ptl_patch\":1}\n{\"key\":\"a\"}\n";
        assert!(Patch::parse(bad).unwrap_err().0.contains("line 2"));
        assert!(
            Patch::parse("{\"ptl_patch\":9}\n")
                .unwrap_err()
                .0
                .contains("version 9")
        );
    }
}
