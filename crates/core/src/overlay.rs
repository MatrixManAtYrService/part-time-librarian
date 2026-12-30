//! The delta layers in force, merged and held in memory: for each key they
//! touch, the newest version (or its removal), which items of the base
//! they hide, and a small term index of their own.

use std::collections::{BTreeMap, HashSet};

use crate::Item;
use crate::files::Delta;
use crate::tokens::{self, Wanted};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub data: Option<Item>,
    pub base_row: Option<u32>,
    /// Which layer this version came from, counting the base as 0.
    pub layer: usize,
}

#[derive(Debug, Default, Clone)]
pub struct Overlay {
    entries: BTreeMap<String, Entry>,
    masked: HashSet<u32>,
    /// word -> (key, weight), for the entries that are not removals.
    terms: BTreeMap<String, Vec<(String, u8)>>,
}

impl Overlay {
    /// Lays a layer over what is here: its items win.
    pub fn apply(&mut self, layer: usize, deltas: Vec<Delta>, searched: &[(&str, u8)]) {
        for delta in deltas {
            if let Some(old) = self.entries.get(&delta.key) {
                self.forget_terms(&delta.key, old.data.clone(), searched);
            }
            // An item keeps its place in the base whichever layer says so.
            let base_row = delta
                .base_row
                .or_else(|| self.entries.get(&delta.key).and_then(|e| e.base_row));
            self.masked.extend(base_row);
            if let Some(item) = &delta.data {
                for (word, weight) in tokens::of_item(item, searched) {
                    self.terms
                        .entry(word)
                        .or_default()
                        .push((delta.key.clone(), weight));
                }
            }
            let entry = Entry {
                data: delta.data,
                base_row,
                layer,
            };
            self.entries.insert(delta.key, entry);
        }
    }

    fn forget_terms(&mut self, key: &str, item: Option<Item>, searched: &[(&str, u8)]) {
        for (word, _) in item.iter().flat_map(|item| tokens::of_item(item, searched)) {
            if let Some(list) = self.terms.get_mut(&word) {
                list.retain(|(k, _)| k != key);
                if list.is_empty() {
                    self.terms.remove(&word);
                }
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.get(key)
    }

    /// Whether the base's item of this number is replaced or removed.
    pub fn masks(&self, row: u32) -> bool {
        self.masked.contains(&row)
    }

    pub fn masked(&self) -> usize {
        self.masked.len()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&String, &Entry)> {
        self.entries.iter()
    }

    /// The entries that have every wanted word, with their scores.
    pub fn search(&self, wanted: &[Wanted]) -> Vec<(String, u32)> {
        let mut found: Option<BTreeMap<&str, u32>> = None;
        for want in wanted {
            let mut here: BTreeMap<&str, u32> = BTreeMap::new();
            for (_, list) in self
                .terms
                .range(want.word.clone()..want.end())
                .filter(|(word, _)| want.matches(word))
            {
                for (key, weight) in list {
                    let best = here.entry(key).or_default();
                    *best = (*best).max(*weight as u32);
                }
            }
            found = Some(match found {
                None => here,
                Some(so_far) => so_far
                    .into_iter()
                    .filter_map(|(key, score)| here.get(key).map(|more| (key, score + more)))
                    .collect(),
            });
        }
        found
            .unwrap_or_default()
            .into_iter()
            .map(|(key, score)| (key.to_string(), score))
            .collect()
    }
}
