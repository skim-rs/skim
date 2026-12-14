use regex::Regex;
use unicode_normalization::UnicodeNormalization;

fn normalized_chars(c: char) -> impl Iterator<Item = char> {
    c.nfd()
        .filter(|&ch| !unicode_normalization::char::is_combining_mark(ch))
}

pub(crate) fn normalize(s: &str) -> String {
    if s.is_ascii() {
        return s.to_owned();
    }
    s.chars().flat_map(normalized_chars).collect()
}

/// Normalize a string and return a mapping from normalized char indices to original char indices.
///
/// Returns (`normalized_string`, mapping) where mapping[i] gives the original char index
/// for the i-th character in the normalized string.
pub fn normalize_with_char_mapping(s: &str) -> (String, Vec<usize>) {
    let mut normalized = String::new();
    let mut mapping = Vec::new();

    for (orig_char_idx, orig_char) in s.chars().enumerate() {
        for ch in normalized_chars(orig_char) {
            normalized.push(ch);
            mapping.push(orig_char_idx);
        }
    }

    (normalized, mapping)
}

pub fn regex_match(choice: &str, pattern: Option<&Regex>) -> Option<(usize, usize)> {
    let pat = pattern?;
    let mat = pat.find(choice)?;
    Some((mat.start(), mat.end()))
}

pub fn contains_upper(string: &str) -> bool {
    for ch in string.chars() {
        if ch.is_uppercase() {
            return true;
        }
    }
    false
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;

    #[test]
    fn normalization_without_mapping_keeps_the_same_text() {
        for input in ["", "hello", "café", "a\u{301}", "한글", "İΣ"] {
            assert_eq!(normalize(input), normalize_with_char_mapping(input).0);
        }
    }

    #[test]
    fn contains_upper_detects_case() {
        assert!(contains_upper("heLlo"));
        assert!(contains_upper("ABC"));
        assert!(!contains_upper("hello"));
        assert!(!contains_upper("123 -_"));
    }

    #[test]
    fn regex_match_finds_and_misses() {
        let re = Regex::new("ba.").unwrap();
        assert_eq!(regex_match("foobar", Some(&re)), Some((3, 6)));
        assert_eq!(regex_match("nope", Some(&re)), None);
        assert_eq!(regex_match("foobar", None), None);
    }
}
