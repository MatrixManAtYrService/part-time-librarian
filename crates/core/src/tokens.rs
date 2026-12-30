//! How text becomes search words. The same function reads the items when
//! an index is built and the box when someone searches it, so the two agree.

use crate::Item;

/// Words longer than this are cut: nobody types them, and one item's junk
/// should not bloat the index.
const MAX_WORD: usize = 40;

/// The words of `text`: runs of letters and digits, lowercased.
pub fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.chars()
                .take(MAX_WORD)
                .flat_map(char::to_lowercase)
                .collect()
        })
}

/// One word of a search: matched whole, or as the start of a word (the one
/// still being typed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub word: String,
    pub prefix: bool,
}

impl Wanted {
    pub fn matches(&self, word: &str) -> bool {
        if self.prefix {
            word.starts_with(&self.word)
        } else {
            word == self.word
        }
    }

    /// The first string that sorts after every word this matches.
    pub fn end(&self) -> String {
        format!(
            "{}{}",
            self.word,
            if self.prefix { char::MAX } else { '\0' }
        )
    }
}

/// What a search box's text asks for. Every word must be found; the last is
/// a prefix unless the text ends with a space.
pub fn query(text: &str) -> Vec<Wanted> {
    let mut wanted: Vec<Wanted> = words(text)
        .map(|word| Wanted {
            word,
            prefix: false,
        })
        .collect();
    if text.chars().last().is_some_and(char::is_alphanumeric)
        && let Some(last) = wanted.last_mut()
    {
        last.prefix = true;
    }
    wanted.dedup();
    wanted
}

/// An item's words and what each counts: the most any column gives it.
pub fn of_item(item: &Item, searched: &[(&str, u8)]) -> Vec<(String, u8)> {
    let mut found: std::collections::BTreeMap<String, u8> = Default::default();
    for (column, weight) in searched {
        let text = match item.get(*column) {
            Some(serde_json::Value::String(text)) => text.clone(),
            Some(serde_json::Value::Null) | None => continue,
            Some(other) => other.to_string(),
        };
        for word in words(&text) {
            let best = found.entry(word).or_default();
            *best = (*best).max(*weight);
        }
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_lowercased_runs_of_letters_and_digits() {
        let got: Vec<String> = words("Radio FM-Centro 91.7, Música!").collect();
        assert_eq!(got, ["radio", "fm", "centro", "91", "7", "música"]);
    }

    #[test]
    fn the_word_being_typed_is_a_prefix() {
        let wanted = query("Jazz fm");
        assert_eq!((wanted[0].word.as_str(), wanted[0].prefix), ("jazz", false));
        assert_eq!((wanted[1].word.as_str(), wanted[1].prefix), ("fm", true));
        assert!(!query("jazz fm ")[1].prefix);
        assert!(wanted[1].matches("fm4") && !wanted[0].matches("jazzy"));
        assert!(wanted[1].end().as_str() > "fmzzzz" && wanted[0].end().as_str() < "jazza");
    }
}
