//! Spelling for what people type into a document: comments, form fields and edited text.
//!
//! A thin layer over `craft-proof`: English is checked with its built-in word list (or SCOWL
//! when the build has craft-i18n's language data), other languages with the Hunspell dictionaries
//! installed on the computer. Words a person adds are kept in a user dictionary file.

use std::ops::Range;

use craft_proof::{IssueKind, Options, ProofLang};

/// A word the dictionary doesn't know: its byte range in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misspelling {
    pub range: Range<usize>,
    pub word: String,
}

fn lang(tag: Option<&str>) -> ProofLang {
    ProofLang::from_tag(tag)
}

/// The misspelled words of `text`, written in the language `tag` (a BCP 47 tag such as `en-GB`;
/// `None` for English). Grammar is not checked: a comment is often a fragment.
pub fn misspellings(text: &str, tag: Option<&str>) -> Vec<Misspelling> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let lang = lang(tag);
    craft_proof::check_text_with(text, &[(0..text.len(), lang)], &Options::default(), false, false)
        .into_iter()
        .filter(|i| i.kind == IssueKind::Spelling && i.start < i.end && i.end <= text.len())
        .filter_map(|i| text.get(i.start..i.end).map(|w| Misspelling { range: i.start..i.end, word: w.to_string() }))
        .collect()
}

/// Up to `max` corrections for `word`, best first.
pub fn suggestions(word: &str, tag: Option<&str>, max: usize) -> Vec<String> {
    craft_proof::suggest_in(word, max, lang(tag))
}

/// Whether `tag`'s language can be checked here (English always can).
pub fn can_check(tag: Option<&str>) -> bool {
    craft_proof::has_dictionary(tag)
}

/// Add `word` to the user dictionary for this run; [`save_user_words`] keeps it.
pub fn add_word(word: &str) {
    craft_proof::add_word(word);
}

/// Read the user dictionary from `path` (one word per line); a missing file is an empty one.
pub fn load_user_words(path: &std::path::Path) {
    craft_proof::load_user_dictionary(path);
}

/// Write the user dictionary to `path`.
pub fn save_user_words(path: &std::path::Path) -> std::io::Result<()> {
    craft_proof::save_user_dictionary(path, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_misspelled_word_is_found_with_corrections_and_an_added_word_is_not() {
        let text = "The resluts are clear.";
        let found = misspellings(text, Some("en-US"));
        assert_eq!(found.iter().map(|m| m.word.as_str()).collect::<Vec<_>>(), ["resluts"]);
        assert_eq!(&text[found[0].range.clone()], "resluts");
        assert!(suggestions("resluts", Some("en-US"), 5).iter().any(|s| s == "results"));
        add_word("Mekurish");
        assert!(misspellings("A Mekurish idea.", Some("en-US")).is_empty());
    }
}
