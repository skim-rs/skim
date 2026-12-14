//! Fuzzy matching algorithms and implementations.
//!
//! This module provides different fuzzy matching algorithms including
//! skim's own algorithm and clangd's algorithm for matching text patterns.

/// Arinae fuzzy matching algorithm (Smith-Waterman with affine gaps)
pub mod arinae;
/// Clangd fuzzy matching algorithm
pub mod clangd;
#[cfg(feature = "frizbee")]
pub mod frizbee;
/// Fzy fuzzy matching algorithm
pub mod fzy;
/// Skim fuzzy matching algorithm
pub mod skim;
mod util;

pub(crate) type IndexType = usize;
pub(crate) type ScoreType = i64;

pub(crate) type MatchIndices = Vec<IndexType>;

/// Trait for fuzzy matching text patterns against choices
pub trait FuzzyMatcher: Send + Sync {
    /// Does the work on `needle` that is shared by all haystacks, once.
    /// Later calls with the same pattern reuse it; other patterns still work.
    /// A config setter called after `prepare` discards it.
    /// Default: no-op.
    #[must_use]
    fn prepare(self, _needle: &str) -> Self
    where
        Self: Sized,
    {
        self
    }

    /// fuzzy match choice with pattern, and return the score & matched indices of characters
    fn fuzzy_indices(&self, choice: &str, pattern: &str) -> Option<(i64, MatchIndices)>;

    /// fuzzy match choice with pattern, and return the score of matching
    fn fuzzy_match(&self, choice: &str, pattern: &str) -> Option<i64> {
        self.fuzzy_indices(choice, pattern).map(|(score, _)| score)
    }

    /// Fuzzy match and return (score, `begin_char_index`, `end_char_index`) without
    /// computing per-character match indices. This avoids the Vec allocation and
    /// traceback that `fuzzy_indices` requires, making it much faster for ranking.
    ///
    /// `begin` is the character index of the first matched pattern character,
    /// `end` is the character index of the last matched pattern character.
    ///
    /// Default implementation falls back to `fuzzy_indices`.
    fn fuzzy_match_range(&self, choice: &str, pattern: &str) -> Option<(i64, usize, usize)> {
        self.fuzzy_indices(choice, pattern).map(|(score, indices)| {
            let begin = indices.first().copied().unwrap_or(0);
            let end = indices.last().copied().unwrap_or(0);
            (score, begin, end)
        })
    }
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;
    use crate::CaseMatching;

    /// A matcher that only implements `fuzzy_indices`, so it exercises the
    /// default `fuzzy_match` / `fuzzy_match_range` implementations.
    struct StubMatcher;

    impl FuzzyMatcher for StubMatcher {
        fn fuzzy_indices(&self, choice: &str, pattern: &str) -> Option<(i64, MatchIndices)> {
            if pattern.is_empty() {
                return Some((0, vec![]));
            }
            // Match only when the pattern is a prefix of the choice.
            choice
                .starts_with(pattern)
                .then(|| (10, (0..pattern.chars().count()).collect()))
        }
    }

    #[test]
    fn default_fuzzy_match_uses_indices_score() {
        assert_eq!(StubMatcher.fuzzy_match("hello", "he"), Some(10));
        assert_eq!(StubMatcher.fuzzy_match("hello", "xy"), None);
    }

    #[test]
    fn default_fuzzy_match_range_spans_first_to_last() {
        assert_eq!(StubMatcher.fuzzy_match_range("hello", "hel"), Some((10, 0, 2)));
        assert_eq!(StubMatcher.fuzzy_match_range("hello", "zz"), None);
    }

    #[test]
    fn default_fuzzy_match_range_empty_indices_default_to_zero() {
        // Empty pattern yields an empty index list, so begin/end fall back to 0.
        assert_eq!(StubMatcher.fuzzy_match_range("hello", ""), Some((0, 0, 0)));
    }

    /// A prepared matcher must give the same results as an unprepared one, for
    /// the prepared needle and for any other pattern.
    #[test]
    fn prepare_does_not_change_results() {
        use crate::fuzzy_matcher::arinae::ArinaeMatcher;
        use crate::fuzzy_matcher::clangd::ClangdMatcher;
        use crate::fuzzy_matcher::fzy::FzyMatcher;
        use crate::fuzzy_matcher::skim::SkimMatcherV2;

        fn check<M: FuzzyMatcher>(name: &str, make: impl Fn() -> M) {
            for needle in ["Fb", "fb", "héL", ""] {
                let (plain, prepared) = (make(), make().prepare(needle));
                for pattern in [needle, "fb", "Fb", "hél"] {
                    for choice in ["FooBar", "foobar", "héllo", "HÉLLO", "x"] {
                        assert_eq!(
                            prepared.fuzzy_indices(choice, pattern),
                            plain.fuzzy_indices(choice, pattern),
                            "{name} needle {needle:?} pattern {pattern:?} choice {choice:?}"
                        );
                        assert_eq!(
                            prepared.fuzzy_match_range(choice, pattern),
                            plain.fuzzy_match_range(choice, pattern),
                            "{name} needle {needle:?} pattern {pattern:?} choice {choice:?}"
                        );
                    }
                }
            }
        }

        for case in [CaseMatching::Respect, CaseMatching::Ignore, CaseMatching::Smart] {
            for typos in [false, true] {
                check("arinae", || ArinaeMatcher::new(case, typos, false));
            }
        }
        check("skim", || SkimMatcherV2::default().smart_case());
        check("clangd", || ClangdMatcher::default().smart_case());
        check("fzy", || FzyMatcher::default().smart_case());
        check("fzy typos", || FzyMatcher::default().smart_case().max_typos(Some(1)));
        #[cfg(feature = "frizbee")]
        for typos in [None, Some(1)] {
            let make = || {
                frizbee::FrizbeeMatcher::default()
                    .case(CaseMatching::Smart)
                    .max_typos(typos)
            };
            check("frizbee", make);
        }
    }

    /// A case setter called after `prepare` must apply to the prepared needle.
    #[test]
    fn setter_after_prepare_applies() {
        use crate::fuzzy_matcher::clangd::ClangdMatcher;
        use crate::fuzzy_matcher::fzy::FzyMatcher;
        use crate::fuzzy_matcher::skim::SkimMatcherV2;

        assert!(
            ClangdMatcher::default()
                .prepare("a")
                .respect_case()
                .fuzzy_indices("A", "a")
                .is_none()
        );
        assert!(
            FzyMatcher::default()
                .prepare("a")
                .respect_case()
                .fuzzy_indices("A", "a")
                .is_none()
        );
        assert!(
            SkimMatcherV2::default()
                .prepare("a")
                .respect_case()
                .fuzzy_indices("A", "a")
                .is_none()
        );
        #[cfg(feature = "frizbee")]
        {
            let m = frizbee::FrizbeeMatcher::default()
                .case(CaseMatching::Ignore)
                .prepare("a");
            assert!(m.case(CaseMatching::Respect).fuzzy_indices("A", "a").is_none());
        }
    }

    /// Regression test for a fuzzer-found panic (fuzz target `fuzzy_match`).
    ///
    /// 'İ' (U+0130) lowercases to two chars, and `char_equal` used to be
    /// asymmetric for such characters. `cheap_matches` compares
    /// `(choice, pattern)` while the matchers' `allow_match` helpers compare
    /// `(pattern, choice)`, so the cheap pre-filter accepted a candidate the DP
    /// then refused to match. The clangd matcher's backtracking loop walked off
    /// the start of its matrix, panicking with "attempt to subtract with
    /// overflow" in debug and an out-of-bounds index in release.
    #[test]
    fn multichar_lowercase_does_not_panic() {
        use crate::fuzzy_matcher::clangd::ClangdMatcher;
        use crate::fuzzy_matcher::fzy::FzyMatcher;
        use crate::fuzzy_matcher::skim::SkimMatcherV2;

        let skim = SkimMatcherV2::default();
        let fzy = FzyMatcher::default();
        let clangd = ClangdMatcher::default();
        let matchers: [(&str, &dyn FuzzyMatcher); 3] = [("skim", &skim), ("fzy", &fzy), ("clangd", &clangd)];

        // The exact crashing input from the fuzz artifact, plus related shapes.
        let cases = [
            ("Jİ:I", "İ:İ"),
            ("I", "İ"),
            ("İ", "I"),
            ("i", "İ"),
            ("İ", "i"),
            ("Jİ:Iİ", "İİ"),
            ("straße", "STRASSE"),
            ("ﬄy", "ffl"),
        ];

        for (choice, pattern) in cases {
            let num_chars = choice.chars().count();
            for (name, matcher) in matchers {
                // Must not panic, and any returned index must be a valid char
                // index into `choice` (the invariant asserted by the fuzzer).
                if let Some((_score, indices)) = matcher.fuzzy_indices(choice, pattern) {
                    for idx in indices {
                        assert!(
                            idx < num_chars,
                            "{name}: match index {idx} out of bounds for {choice:?} ({num_chars} chars)"
                        );
                    }
                }
            }
        }
    }
}
