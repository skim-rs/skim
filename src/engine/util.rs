use regex::Regex;
use unicode_normalization::UnicodeNormalization;

/// Normalize a string and return a mapping from normalized char indices to original char indices.
///
/// Returns (`normalized_string`, mapping) where mapping[i] gives the original char index
/// for the i-th character in the normalized string.
pub fn normalize_with_char_mapping(s: &str) -> (String, Vec<usize>) {
    let mut normalized = String::new();
    let mut mapping = Vec::new();

    for (orig_char_idx, orig_char) in s.chars().enumerate() {
        // Decompose this character into NFD form
        for decomposed_char in orig_char.nfd() {
            if !unicode_normalization::char::is_combining_mark(decomposed_char) {
                normalized.push(decomposed_char);
                mapping.push(orig_char_idx);
            }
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
