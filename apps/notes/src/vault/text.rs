//! Case-insensitive matching that also treats composed and decomposed accents
//! alike, so that a name typed as "Über" finds a file macOS stored as
//! "U" followed by a combining diaeresis.

use std::ops::Range;

/// Lowercase letters with the combining marks that compose with them.
const COMPOSED: &[(char, char, char)] = &[
    ('a', '\u{300}', 'à'),
    ('a', '\u{301}', 'á'),
    ('a', '\u{302}', 'â'),
    ('a', '\u{303}', 'ã'),
    ('a', '\u{308}', 'ä'),
    ('a', '\u{30a}', 'å'),
    ('c', '\u{327}', 'ç'),
    ('c', '\u{30c}', 'č'),
    ('e', '\u{300}', 'è'),
    ('e', '\u{301}', 'é'),
    ('e', '\u{302}', 'ê'),
    ('e', '\u{308}', 'ë'),
    ('e', '\u{30c}', 'ě'),
    ('i', '\u{300}', 'ì'),
    ('i', '\u{301}', 'í'),
    ('i', '\u{302}', 'î'),
    ('i', '\u{308}', 'ï'),
    ('n', '\u{303}', 'ñ'),
    ('o', '\u{300}', 'ò'),
    ('o', '\u{301}', 'ó'),
    ('o', '\u{302}', 'ô'),
    ('o', '\u{303}', 'õ'),
    ('o', '\u{308}', 'ö'),
    ('r', '\u{30c}', 'ř'),
    ('s', '\u{30c}', 'š'),
    ('u', '\u{300}', 'ù'),
    ('u', '\u{301}', 'ú'),
    ('u', '\u{302}', 'û'),
    ('u', '\u{308}', 'ü'),
    ('y', '\u{301}', 'ý'),
    ('z', '\u{30c}', 'ž'),
];

fn compose(base: char, mark: char) -> Option<char> {
    COMPOSED
        .iter()
        .find(|(letter, combining, _)| *letter == base && *combining == mark)
        .map(|(_, _, composed)| *composed)
}

/// The folded form of `text`, with the byte offset in `text` of every folded
/// character. Line breaks stay where they are.
fn fold_with_offsets(text: &str) -> (String, Vec<(usize, usize)>) {
    let mut folded = String::with_capacity(text.len());
    let mut offsets: Vec<(usize, usize)> = Vec::new();
    for (start, character) in text.char_indices() {
        for lower in character.to_lowercase() {
            if ('\u{300}'..='\u{36f}').contains(&lower)
                && let Some(base) = folded.chars().next_back()
                && let Some(composed) = compose(base, lower)
            {
                folded.pop();
                folded.push(composed);
                continue;
            }
            offsets.push((folded.len(), start));
            folded.push(lower);
        }
    }
    offsets.push((folded.len(), text.len()));
    (folded, offsets)
}

/// The folded form of `text` used for all comparisons.
pub(crate) fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    fold_with_offsets(text).0
}

/// The byte range in `text` of the first match of `folded_needle`, which must
/// already be folded.
pub(crate) fn find_folded(text: &str, folded_needle: &str) -> Option<Range<usize>> {
    if folded_needle.is_empty() {
        return None;
    }
    let (folded, offsets) = fold_with_offsets(text);
    let start = folded.find(folded_needle)?;
    let end = start + folded_needle.len();
    let original = |position: usize| {
        let index = offsets.partition_point(|(folded_at, _)| *folded_at < position);
        offsets.get(index).map_or(text.len(), |(_, at)| *at)
    };
    Some(original(start)..original(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_and_decomposed_umlauts_match() {
        assert_eq!(fold("ÜBER"), fold("U\u{308}ber"));
        assert_eq!(fold("Straße"), "straße");
    }

    #[test]
    fn a_match_maps_back_to_the_original_bytes() {
        let text = "Die U\u{308}bersicht";
        let range = find_folded(text, &fold("übersicht")).expect("found");
        assert_eq!(&text[range], "U\u{308}bersicht");
        assert_eq!(find_folded("İstanbul", "stan"), Some(2..6));
        assert_eq!(find_folded("abc", "x"), None);
    }
}
