//! Split match engine for matching against different parts of items based on a delimiter.
//!
//! This engine splits both the query and item text on a delimiter character, then matches
//! the query parts against the corresponding item parts.

use crate::engine::factory::AndOrEngineFactory;
use crate::{CaseMatching, MatchEngine, MatchEngineFactory, MatchRange, MatchResult, Rank, SkimItem};
use std::fmt::{Display, Error, Formatter};

/// Engine that matches by splitting query and item on a delimiter
pub struct SplitMatchEngine {
    /// The engine to match the "before delimiter" part
    before_engine: Box<dyn MatchEngine>,
    /// The engine to match the "after delimiter" part
    after_engine: Box<dyn MatchEngine>,
    /// The delimiter character used for splitting
    delimiter: char,
    /// Highlight group of each group of the "before" engine
    before_groups: Vec<u16>,
    /// Highlight group of each group of the "after" engine
    after_groups: Vec<u16>,
    /// Engines that must also match, against the whole item, with their highlight group
    whole_item: Vec<(Box<dyn MatchEngine>, u16)>,
}

impl SplitMatchEngine {
    /// Creates a new split match engine. The "before" part is highlighted with group 0 and
    /// the "after" part with group 1: see [`SplitMatchEngine::groups`].
    pub fn new(before_engine: Box<dyn MatchEngine>, after_engine: Box<dyn MatchEngine>, delimiter: char) -> Self {
        Self {
            before_engine,
            after_engine,
            delimiter,
            before_groups: vec![0],
            after_groups: vec![1],
            whole_item: Vec::new(),
        }
    }

    /// Sets the highlight groups of the parts: the i-th group of the "before" (or "after")
    /// engine is highlighted with `before[i]` (or `after[i]`). Missing entries keep `i`.
    #[must_use]
    pub fn groups(mut self, before: Vec<u16>, after: Vec<u16>) -> Self {
        self.before_groups = before;
        self.after_groups = after;
        self
    }

    /// Adds an engine that must also match, against the whole item. Its matches are
    /// highlighted with `group`.
    #[must_use]
    pub fn whole_item_term(mut self, engine: Box<dyn MatchEngine>, group: u16) -> Self {
        self.whole_item.push((engine, group));
        self
    }

    /// Splits `text` on the first delimiter: returns (delimiter char index, before, after).
    fn split<'a>(&self, text: &'a str) -> Option<(usize, &'a str, &'a str)> {
        // Find the delimiter in the item text (by char position)
        let delimiter_char_idx = text.chars().position(|c| c == self.delimiter)?;

        // Get byte position for slicing
        let delimiter_byte_pos = text.char_indices().nth(delimiter_char_idx).map(|(i, _)| i)?;

        Some((
            delimiter_char_idx,
            &text[..delimiter_byte_pos],
            &text[delimiter_byte_pos + self.delimiter.len_utf8()..],
        ))
    }
}

/// `map[group]`, or `group` past the end of `map`.
fn map_group(map: &[u16], group: u16) -> u16 {
    map.get(usize::from(group)).copied().unwrap_or(group)
}

impl MatchEngine for SplitMatchEngine {
    fn match_rank(&self, item: &dyn SkimItem) -> Option<Rank> {
        let text = item.text();
        let (_, text_before, text_after) = self.split(&text)?;
        let rank = self.before_engine.match_rank(&StringItem(text_before.to_string()))?;
        self.after_engine.match_rank(&StringItem(text_after.to_string()))?;
        for (engine, _) in &self.whole_item {
            engine.match_rank(item)?;
        }
        Some(rank)
    }

    fn match_item(&self, item: &dyn SkimItem) -> Option<MatchResult> {
        let text = item.text();
        let (delimiter_char_idx, text_before, text_after) = self.split(&text)?;

        // Create wrapper items for each part
        let before_item: &dyn SkimItem = &StringItem(text_before.to_string());
        let after_item: &dyn SkimItem = &StringItem(text_after.to_string());

        // Match both parts
        let before_result = self.before_engine.match_item(before_item)?;
        let after_result = self.after_engine.match_item(after_item)?;
        let whole_item = self
            .whole_item
            .iter()
            .map(|(engine, group)| Some(engine.match_item(item)?.matched_range.map_groups(|_| *group)))
            .collect::<Option<Vec<_>>>()?;

        // Combine the results - use rank from first result (like AndEngine does)
        let rank = before_result.rank;

        // The "after" part starts after the delimiter. Each part's groups are mapped to the
        // position of their term in the query.
        let before_range = before_result
            .matched_range
            .map_groups(|g| map_group(&self.before_groups, g));
        let after_range = after_result
            .matched_range
            .offset(delimiter_char_idx + 1)
            .map_groups(|g| map_group(&self.after_groups, g));
        let matched_range = MatchRange::from_spans(
            [&before_range, &after_range]
                .into_iter()
                .chain(&whole_item)
                .flat_map(|range| range.spans().iter().copied()),
        );

        Some(MatchResult { rank, matched_range })
    }
}

impl Display for SplitMatchEngine {
    fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
        write!(
            f,
            "(Split[{}]: {} | {}",
            self.delimiter, self.before_engine, self.after_engine
        )?;
        for (engine, _) in &self.whole_item {
            write!(f, ", whole item: {engine}")?;
        }
        write!(f, ")")
    }
}

/// Simple string wrapper implementing `SkimItem` for split matching
struct StringItem(String);

impl SkimItem for StringItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed(&self.0)
    }
}

//------------------------------------------------------------------------------
// SplitMatchEngineFactory - wraps another factory and handles split matching

/// Factory that handles split matching by wrapping another engine factory.
///
/// It also parses AND (space) and OR (`|`) terms, like [`AndOrEngineFactory`]: the first
/// delimiter of the query splits its terms in two. The terms before it match the part of
/// the items before their first delimiter, the terms after it match the part after it, so
/// `readme:foo`, `readme: foo` and `readme : foo` are the same query. Terms match whole items
/// when the query has no delimiter outside of OR groups, and an OR alternative containing
/// the delimiter (`a:b | x:y`) is split on its own and matches whole items.
pub struct SplitMatchEngineFactory {
    inner: Box<dyn MatchEngineFactory>,
    delimiter: char,
}

impl SplitMatchEngineFactory {
    /// Creates a new split match engine factory
    pub fn new(inner: impl MatchEngineFactory + 'static, delimiter: char) -> Self {
        Self {
            inner: Box::new(inner),
            delimiter,
        }
    }
}

impl MatchEngineFactory for SplitMatchEngineFactory {
    fn create_engine_with_case(&self, query: &str, case: CaseMatching) -> Box<dyn MatchEngine> {
        if query.trim().is_empty() {
            return self.inner.create_engine_with_case(query, case);
        }
        let terms = AndOrEngineFactory::and_terms(query);
        let split_term = terms
            .iter()
            .position(|term| !term.contains('|') && term.contains(self.delimiter));
        let Some(split_term) = split_term else {
            let factory = TermSplitFactory {
                inner: &*self.inner,
                delimiter: self.delimiter,
            };
            return AndOrEngineFactory::engine_from_terms(&factory, &terms, case);
        };

        // Each term gets the next highlight group, in query order. The terms before the
        // delimiter match before the item delimiter, the ones after it after the item
        // delimiter, and OR groups containing the delimiter (`a:b|x:y`) match whole items.
        let (head, tail) = terms[split_term].split_once(self.delimiter).unwrap_or_default();
        let is_whole_item = |term: &str| term.contains('|') && term.contains(self.delimiter);
        let mut groups = 0u16..;
        let (mut before, mut after, mut whole) = (Vec::new(), Vec::new(), Vec::new());
        for (i, term) in terms.iter().enumerate() {
            if i == split_term {
                if !head.is_empty() {
                    before.push((head.to_string(), groups.next().unwrap_or(u16::MAX)));
                }
                if !tail.is_empty() {
                    after.push((tail.to_string(), groups.next().unwrap_or(u16::MAX)));
                }
                continue;
            }
            let group = groups.next().unwrap_or(u16::MAX);
            if is_whole_item(term) {
                whole.push((term.clone(), group));
            } else if i < split_term {
                before.push((term.clone(), group));
            } else {
                after.push((term.clone(), group));
            }
        }
        debug!(
            "Split match: {before:?} {} {after:?}, whole items: {whole:?}",
            self.delimiter
        );

        let side = |terms: &[(String, u16)]| {
            let (terms, groups): (Vec<String>, Vec<u16>) = terms.iter().cloned().unzip();
            (
                AndOrEngineFactory::engine_from_terms(&*self.inner, &terms, case),
                groups,
            )
        };
        let ((before_engine, before_groups), (after_engine, after_groups)) = (side(&before), side(&after));
        let term_split = TermSplitFactory {
            inner: &*self.inner,
            delimiter: self.delimiter,
        };
        let mut engine =
            SplitMatchEngine::new(before_engine, after_engine, self.delimiter).groups(before_groups, after_groups);
        for (term, group) in whole {
            engine = engine.whole_item_term(AndOrEngineFactory::engine_from_terms(&term_split, &[term], case), group);
        }
        Box::new(engine)
    }
}

/// Splits a single OR alternative on the delimiter, or passes it through.
struct TermSplitFactory<'a> {
    inner: &'a dyn MatchEngineFactory,
    delimiter: char,
}

impl MatchEngineFactory for TermSplitFactory<'_> {
    fn create_engine_with_case(&self, query: &str, case: CaseMatching) -> Box<dyn MatchEngine> {
        let Some((before, after)) = query.split_once(self.delimiter) else {
            return self.inner.create_engine_with_case(query, case);
        };
        // An OR group counts as one query term: both parts get the same highlight group
        Box::new(
            SplitMatchEngine::new(
                self.inner.create_engine_with_case(before, case),
                self.inner.create_engine_with_case(after, case),
                self.delimiter,
            )
            .groups(vec![0], vec![0]),
        )
    }
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;
    use crate::MatchRange;
    use crate::engine::exact::{ExactEngine, ExactMatchingParam};
    use crate::prelude::ExactOrFuzzyEngineFactory;

    /// A stub engine that returns a fixed match range, regardless of the item.
    struct StubEngine(MatchRange);

    impl MatchEngine for StubEngine {
        fn match_item(&self, _item: &dyn SkimItem) -> Option<MatchResult> {
            Some(MatchResult {
                rank: crate::Rank::default(),
                matched_range: self.0.clone(),
            })
        }
    }

    impl Display for StubEngine {
        fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
            write!(f, "Stub")
        }
    }

    fn exact(query: &str) -> Box<dyn MatchEngine> {
        Box::new(ExactEngine::builder(query, ExactMatchingParam::default()).build())
    }

    #[test]
    fn no_delimiter_in_item_returns_none() {
        let engine = SplitMatchEngine::new(exact("a"), exact("b"), ':');
        assert!(engine.match_item(&"no delimiter here".to_string()).is_none());
    }

    #[test]
    fn matches_both_sides_of_delimiter() {
        let engine = SplitMatchEngine::new(exact("ab"), exact("cd"), ':');
        let result = engine.match_item(&"ab:cd".to_string());
        assert!(result.is_some());
    }

    #[test]
    fn char_range_results_are_offset_and_combined() {
        // Before matches chars 0..2 of "ab"; after matches chars 0..2 of "cd"
        // which become 3..5 after the delimiter offset.
        let engine = SplitMatchEngine::new(
            Box::new(StubEngine(MatchRange::from_char_range(0..2))),
            Box::new(StubEngine(MatchRange::from_char_range(0..2))),
            ':',
        );
        let result = engine.match_item(&"ab:cd".to_string()).unwrap();
        // Each part is highlighted as its own term.
        let expected: MatchRange = [MatchRange::from_char_range(0..2), MatchRange::from_char_range(3..5)]
            .into_iter()
            .collect();
        assert_eq!(result.matched_range, expected);
        assert_eq!(result.matched_range.spans()[1].group, 1);
    }

    #[test]
    fn after_engine_failure_returns_none() {
        let engine = SplitMatchEngine::new(exact("ab"), exact("zzz"), ':');
        assert!(engine.match_item(&"ab:cd".to_string()).is_none());
    }

    #[test]
    fn partial_results_are_offset_past_the_delimiter() {
        let engine = SplitMatchEngine::new(
            Box::new(StubEngine(MatchRange::from_char_range(1..2))),
            Box::new(StubEngine(MatchRange::from_char_range(1..2))),
            ':',
        );
        let result = engine.match_item(&"abc:def".to_string()).unwrap();
        // before: char 1 ('b'); after: char 1 of "def" offset past "abc:" → char 5 ('e').
        let chars: Vec<_> = result.matched_range.char_indices().collect();
        assert_eq!(chars, vec![(1, 0), (5, 1)]);
    }

    #[test]
    fn display_shows_both_engines_and_delimiter() {
        let engine = SplitMatchEngine::new(exact("a"), exact("b"), ':');
        let s = format!("{engine}");
        assert!(s.starts_with("(Split[:]:"));
    }

    #[test]
    fn factory_without_delimiter_passes_through() {
        let factory = SplitMatchEngineFactory::new(ExactOrFuzzyEngineFactory::builder().build(), ':');
        let engine = factory.create_engine_with_case("foo", crate::CaseMatching::Smart);
        // Plain query, no delimiter → behaves like the inner engine.
        assert!(engine.match_item(&"foobar".to_string()).is_some());
    }

    #[test]
    fn factory_with_delimiter_builds_split_engine() {
        let factory = SplitMatchEngineFactory::new(ExactOrFuzzyEngineFactory::builder().build(), ':');
        let engine = factory.create_engine_with_case("ab:cd", crate::CaseMatching::Smart);
        assert!(engine.match_item(&"ab:cd".to_string()).is_some());
        assert!(engine.match_item(&"ab:xy".to_string()).is_none());
    }

    fn split_factory() -> SplitMatchEngineFactory {
        SplitMatchEngineFactory::new(ExactOrFuzzyEngineFactory::builder().build(), ':')
    }

    /// (rank, highlighted chars with their group) of `query` on `item`.
    fn matched(query: &str, item: &str) -> Option<(Rank, Vec<(usize, u16)>)> {
        let engine = split_factory().create_engine_with_case(query, CaseMatching::Smart);
        let rank = engine.match_rank(&item.to_string());
        let result = engine.match_item(&item.to_string());
        assert_eq!(
            rank,
            result.as_ref().map(|r| r.rank),
            "match_rank != match_item for {query:?}"
        );
        result.map(|r| (r.rank, r.matched_range.char_indices().collect()))
    }

    #[test]
    fn spaces_around_the_query_delimiter_do_not_matter() {
        let items = [
            "readme:foo.rs",
            "foo/readme:bar",
            "readme.md:src/foo",
            "notes:readme foo",
            "nodelim",
        ];
        for item in items {
            let expected = matched("readme:foo", item);
            for query in ["readme: foo", "readme :foo", "readme : foo", " readme:  foo "] {
                assert_eq!(matched(query, item), expected, "{query:?} on {item:?}");
            }
        }
        // `foo` must match after the delimiter, even when the query has a space
        assert!(matched("readme: foo", "foo/readme:bar").is_none());
        assert!(matched("readme: foo", "readme.md:src/foo").is_some());
    }

    #[test]
    fn highlight_groups_follow_the_query_terms() {
        // a, b before the delimiter, c, d after it
        let (_, chars) = matched("a b:c d", "xa yb:zc wd").unwrap();
        assert_eq!(chars, vec![(1, 0), (4, 1), (7, 2), (10, 3)]);
        let (_, chars) = matched("a b : c d", "xa yb:zc wd").unwrap();
        assert_eq!(chars, vec![(1, 0), (4, 1), (7, 2), (10, 3)]);
        // nothing before the delimiter: the first term after it gets group 0
        let (_, chars) = matched(":c d", "xa yb:zc wd").unwrap();
        assert_eq!(chars, vec![(7, 0), (10, 1)]);
    }

    #[test]
    fn terms_match_whole_items_without_a_query_delimiter() {
        assert!(matched("foo", "baz:foo").is_some());
        assert!(matched("baz foo", "baz:foo").is_some());
    }

    #[test]
    fn or_alternatives_with_the_delimiter_are_split_on_their_own() {
        // an OR group is one query term: both parts of the alternative share its group
        let (_, chars) = matched("a:b | x:y", "x:yz").unwrap();
        assert_eq!(chars, vec![(0, 0), (2, 0)]);
        assert!(matched("a:b | x:y", "y:x").is_none());
        // an OR group does not split the other terms
        assert!(matched("a:b|x:y z", "x:y z").is_some());
    }

    #[test]
    fn or_alternatives_with_the_delimiter_match_whole_items_next_to_a_split_term() {
        // `a:b|x:y` matches the whole item (x before, y after its delimiter), while `z:w`
        // splits the other terms: z before, w after. Groups follow the query order.
        let (_, chars) = matched("a:b|x:y z:w", "xz:yw").unwrap();
        assert_eq!(chars, vec![(0, 0), (1, 1), (3, 0), (4, 2)]);
        assert!(matched("a:b|x:y z:w", "xz:wy").is_some());
        assert!(matched("a:b|x:y z:w", "z:w").is_none());

        let exact = SplitMatchEngineFactory::new(ExactOrFuzzyEngineFactory::builder().exact_mode(true).build(), ':');
        let engine = exact.create_engine_with_case("a:b|x:y z:w", CaseMatching::Smart);
        assert!(engine.match_item(&"xz:yw".to_string()).is_some());
        assert!(engine.match_rank(&"xz:yw".to_string()).is_some());
    }

    #[test]
    fn or_alternatives_keep_their_group_next_to_other_terms() {
        // without a split term, the OR group is term 0 and `z` term 1
        let (_, chars) = matched("a:b|x:y z", "x:yz").unwrap();
        assert_eq!(chars, vec![(0, 0), (2, 0), (3, 1)]);
    }
}
