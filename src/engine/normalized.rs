//! Normalized match engine for matching with Unicode normalization (removing diacritics).
//!
//! This engine wraps another engine and normalizes both the query and item text before matching,
//! then maps the results back to the original text.

use std::borrow::Cow;
use std::fmt::{Display, Error, Formatter};

use crate::engine::util::{normalize, normalize_with_char_mapping, normalized_len};
use crate::{CaseMatching, MatchEngine, MatchEngineFactory, MatchResult, Rank, SkimItem};

/// Engine that normalizes text before matching
pub struct NormalizedEngine {
    /// The underlying engine to match normalized text
    inner: Box<dyn MatchEngine>,
}

impl NormalizedEngine {
    /// Creates a new normalized match engine
    pub fn new(inner: Box<dyn MatchEngine>) -> Self {
        Self { inner }
    }
}

impl MatchEngine for NormalizedEngine {
    fn match_rank(&self, item: &dyn SkimItem) -> Option<Rank> {
        let item_text = item.text();
        self.inner
            .match_rank(&NormalizedItem::new(item, &item_text, normalize(&item_text)))
    }

    fn match_item(&self, item: &dyn SkimItem) -> Option<MatchResult> {
        let item_text = item.text();

        // Normalize the item text
        let (normalized_text, char_mapping) = normalize_with_char_mapping(&item_text);

        // Create a wrapper item with normalized text
        let normalized_item: &dyn SkimItem = &NormalizedItem::new(item, &item_text, normalized_text);

        // Match using the inner engine
        let mut result = self.inner.match_item(normalized_item)?;

        // Map the matched range back to the original text
        result.matched_range = result.matched_range.map_chars(|i| char_mapping.get(i).copied());

        Some(result)
    }
}

impl Display for NormalizedEngine {
    fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
        write!(f, "(Normalized: {})", self.inner)
    }
}

/// An item as the inner engine sees it: the normalized text and the matching ranges (`--nth`) in it
struct NormalizedItem {
    text: String,
    matching_ranges: Option<Vec<(usize, usize)>>,
}

impl NormalizedItem {
    /// `original` is the text of `item`, `text` the same text normalized.
    fn new(item: &dyn SkimItem, original: &str, text: String) -> Self {
        // Normalizing can change the length of the text before a range, and of the range itself.
        let normalized_idx = |idx: usize| normalized_len(&original[..idx.min(original.len())]);
        let matching_ranges = item.get_matching_ranges().map(|ranges| {
            ranges
                .iter()
                .map(|&(start, end)| (normalized_idx(start), normalized_idx(end)))
                .collect()
        });
        Self { text, matching_ranges }
    }
}

impl SkimItem for NormalizedItem {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.text)
    }

    fn get_matching_ranges(&self) -> Option<&[(usize, usize)]> {
        self.matching_ranges.as_deref()
    }
}

//------------------------------------------------------------------------------
// NormalizedEngineFactory - wraps another factory and handles normalization

/// Factory that handles normalization by wrapping another engine factory
pub struct NormalizedEngineFactory {
    inner: Box<dyn MatchEngineFactory>,
}

impl NormalizedEngineFactory {
    /// Creates a new normalized engine factory
    pub fn new(inner: impl MatchEngineFactory + 'static) -> Self {
        Self { inner: Box::new(inner) }
    }
}

impl MatchEngineFactory for NormalizedEngineFactory {
    fn create_engine_with_case(&self, query: &str, case: CaseMatching) -> Box<dyn MatchEngine> {
        let inner_engine = self.inner.create_engine_with_case(&normalize(query), case);

        // Wrap it in a NormalizedEngine
        Box::new(NormalizedEngine::new(inner_engine))
    }
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;
    use crate::MatchRange;
    use crate::engine::exact::{ExactEngine, ExactMatchingParam};
    use crate::prelude::ExactOrFuzzyEngineFactory;

    /// A test item with explicit matching ranges, like the ones `--nth` gives.
    struct RangedItem(&'static str, Vec<(usize, usize)>);

    impl SkimItem for RangedItem {
        fn text(&self) -> Cow<'_, str> {
            Cow::Borrowed(self.0)
        }

        fn get_matching_ranges(&self) -> Option<&[(usize, usize)]> {
            Some(&self.1)
        }
    }

    #[test]
    fn matches_through_diacritics() {
        // Inner exact engine searches for the ASCII form; the normalized engine
        // strips the accent from the item text before matching.
        let inner = Box::new(ExactEngine::builder("cafe", ExactMatchingParam::default()).build());
        let engine = NormalizedEngine::new(inner);
        let result = engine.match_item(&"café".to_string());
        assert!(result.is_some());
    }

    #[test]
    fn no_match_returns_none() {
        let inner = Box::new(ExactEngine::builder("zzz", ExactMatchingParam::default()).build());
        let engine = NormalizedEngine::new(inner);
        assert!(engine.match_item(&"café".to_string()).is_none());
    }

    #[test]
    fn display_includes_inner_engine() {
        let inner = Box::new(ExactEngine::builder("x", ExactMatchingParam::default()).build());
        let engine = NormalizedEngine::new(inner);
        assert!(format!("{engine}").starts_with("(Normalized:"));
    }

    #[test]
    fn factory_creates_normalized_engine() {
        let factory = NormalizedEngineFactory::new(ExactOrFuzzyEngineFactory::builder().build());
        let engine = factory.create_engine_with_case("cafe", CaseMatching::Smart);
        // The accented item should match the normalized query.
        assert!(engine.match_item(&"café".to_string()).is_some());
    }

    /// Inner engine that always returns a fixed `CharRange`, so the normalized
    /// engine's `CharRange` remapping branch is exercised.
    struct CharRangeStub(usize, usize);

    impl MatchEngine for CharRangeStub {
        fn match_item(&self, _item: &dyn SkimItem) -> Option<MatchResult> {
            Some(MatchResult {
                rank: crate::Rank::default(),
                matched_range: MatchRange::from_char_range(self.0..self.1),
            })
        }
    }

    impl Display for CharRangeStub {
        fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
            write!(f, "CharRangeStub")
        }
    }

    #[test]
    fn char_range_is_mapped_back_to_original() {
        // café → cafe is a 1:1 normalization, so the char range is unchanged.
        let engine = NormalizedEngine::new(Box::new(CharRangeStub(1, 3)));
        let result = engine.match_item(&"café".to_string()).unwrap();
        assert_eq!(result.matched_range, MatchRange::from_char_range(1..3));
    }

    #[test]
    fn empty_char_range_maps_to_zero() {
        // An empty range (end == 0) maps straight back to (0, 0).
        let engine = NormalizedEngine::new(Box::new(CharRangeStub(0, 0)));
        let result = engine.match_item(&"café".to_string()).unwrap();
        assert_eq!(result.matched_range, MatchRange::default());
    }

    /// Inner engine returning fixed `Chars` indices, exercising the
    /// `map_char_indices_to_original` remapping branch.
    struct CharsStub(Vec<usize>);

    impl MatchEngine for CharsStub {
        fn match_item(&self, _item: &dyn SkimItem) -> Option<MatchResult> {
            Some(MatchResult {
                rank: crate::Rank::default(),
                matched_range: MatchRange::from_char_indices(self.0.clone()),
            })
        }
    }

    impl Display for CharsStub {
        fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
            write!(f, "CharsStub")
        }
    }

    #[test]
    fn chars_indices_are_mapped_back_to_original() {
        // 1:1 normalization (café → cafe) keeps the char indices unchanged.
        let engine = NormalizedEngine::new(Box::new(CharsStub(vec![0, 2])));
        let result = engine.match_item(&"café".to_string()).unwrap();
        assert_eq!(result.matched_range, MatchRange::from_char_indices([0, 2]));
    }

    #[test]
    fn matches_only_inside_the_matching_ranges() {
        let factory = NormalizedEngineFactory::new(ExactOrFuzzyEngineFactory::builder().build());
        // The second field of "naïve café": its bytes move from 7..12 to 6..10 once normalized.
        let item = RangedItem("naïve café", vec![(7, 12)]);
        for (query, expected) in [
            ("cafe", Some(6..10)),
            ("'cafe", Some(6..10)),
            ("^cafe$", Some(6..10)),
            ("!naive", Some(0..0)),
            ("naive", None),
            ("'e", Some(9..10)),
            ("!cafe", None),
        ] {
            let engine = factory.create_engine_with_case(query, CaseMatching::Smart);
            let result = engine.match_item(&item);
            assert_eq!(engine.match_rank(&item), result.as_ref().map(|r| r.rank), "{query:?}");
            assert_eq!(
                result.map(|r| r.matched_range),
                expected.map(MatchRange::from_char_range),
                "{query:?}"
            );
        }
    }

    #[test]
    fn matching_ranges_out_of_bounds_or_missing() {
        let factory = NormalizedEngineFactory::new(ExactOrFuzzyEngineFactory::builder().build());
        for query in ["cafe", "'cafe"] {
            let engine = factory.create_engine_with_case(query, CaseMatching::Smart);
            // A range past the end of the text is cut, no range at all matches nothing.
            assert!(engine.match_item(&RangedItem("café", vec![(0, 99)])).is_some());
            assert!(engine.match_item(&RangedItem("café", vec![(99, 100)])).is_none());
            assert!(engine.match_item(&RangedItem("café", vec![])).is_none());
        }
    }
}
