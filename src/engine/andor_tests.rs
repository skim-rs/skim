use super::*;
use crate::MatchRange;
use crate::engine::exact::{ExactEngine, ExactMatchingParam};

fn exact(query: &str) -> Box<dyn MatchEngine> {
    Box::new(ExactEngine::builder(query, ExactMatchingParam::default()).build())
}

#[test]
fn or_engine_matches_if_any_subengine_matches() {
    let engine = OrEngine::builder().engines(vec![exact("foo"), exact("zzz")]).build();
    assert!(engine.match_item(&"a foo bar".to_string()).is_some());
}

#[test]
fn or_engine_returns_none_when_no_subengine_matches() {
    let engine = OrEngine::builder().engines(vec![exact("xxx"), exact("zzz")]).build();
    assert!(engine.match_item(&"a foo bar".to_string()).is_none());
}

#[test]
fn or_engine_empty_returns_none() {
    let engine = OrEngine::builder().build();
    assert!(engine.match_item(&"anything".to_string()).is_none());
}

#[test]
fn and_engine_single_engine_fast_path() {
    let engine = AndEngine::builder().engines(vec![exact("foo")]).build();
    assert!(engine.match_item(&"foobar".to_string()).is_some());
    assert!(engine.match_item(&"nope".to_string()).is_none());
}

#[test]
fn and_engine_requires_all_subengines_to_match() {
    let engine = AndEngine::builder().engines(vec![exact("foo"), exact("bar")]).build();
    // Both substrings present -> matched, each term highlighted with its own group.
    let result = engine.match_item(&"foo and bar".to_string()).unwrap();
    let spans: Vec<_> = result
        .matched_range
        .spans()
        .iter()
        .map(|s| (s.start, s.end, s.group))
        .collect();
    assert_eq!(spans, vec![(0, 3, 0), (8, 11, 1)]);

    // Missing one substring -> no match.
    assert!(engine.match_item(&"foo only".to_string()).is_none());
}

#[test]
fn and_engine_empty_returns_none() {
    // With no sub-engines the multi-engine path collects nothing and bails.
    let engine = AndEngine::builder().build();
    assert!(engine.match_item(&"anything".to_string()).is_none());
}

/// `match_rank` must give the same rank as `match_item` for both combinators.
#[test]
fn match_rank_equals_match_item_rank() {
    let and = AndEngine::builder().engines(vec![exact("foo"), exact("bar")]).build();
    let or = OrEngine::builder().engines(vec![exact("foo"), exact("bar")]).build();
    let engines: [&dyn MatchEngine; 2] = [&and, &or];
    for engine in engines {
        for text in ["foo and bar", "bar only", "nothing"] {
            let item = text.to_string();
            assert_eq!(
                engine.match_rank(&item),
                engine.match_item(&item).map(|r| r.rank),
                "{engine} {text}"
            );
        }
    }
}

/// An inverse term has no position, so it must not change the span of the other terms.
#[test]
fn inverse_term_does_not_move_the_span() {
    let inverse = |query: &str| -> Box<dyn MatchEngine> {
        let mut param = ExactMatchingParam::default();
        param.inverse = true;
        Box::new(ExactEngine::builder(query, param).build())
    };
    let item = "a foo bar".to_string();
    for (engines, span) in [
        (vec![exact("foo"), inverse("zzz")], (2, 5)),
        (vec![inverse("zzz"), exact("foo")], (2, 5)),
        (vec![exact("bar"), inverse("zzz"), exact("foo")], (2, 9)),
        (vec![inverse("yyy"), inverse("zzz")], (0, 0)),
    ] {
        let engine = AndEngine::builder().engines(engines).build();
        let rank = engine.match_rank(&item).unwrap();
        assert_eq!((rank.begin, rank.end), span, "{engine}");
        assert_eq!(engine.match_item(&item).unwrap().rank, rank, "{engine}");
    }
}

#[test]
fn display_formats_combinators() {
    let or = OrEngine::builder().engines(vec![exact("a")]).build();
    assert!(format!("{or}").starts_with("(Or:"));
    let and = AndEngine::builder().engines(vec![exact("a")]).build();
    assert!(format!("{and}").starts_with("(And:"));
}

fn result(range: MatchRange, score: i32, begin: i32, end: i32) -> MatchResult {
    MatchResult {
        rank: crate::Rank {
            score,
            begin,
            end,
            ..Default::default()
        },
        matched_range: range,
    }
}

#[test]
fn merge_tags_each_term_with_its_group() {
    // Scores are summed and begin/end take the widest span.
    let merged = AndEngine::merge_matched_items(vec![
        result(MatchRange::from_char_range(0..2), 5, 0, 2),
        result(MatchRange::from_char_indices([4, 5]), 3, 4, 5),
    ]);
    assert_eq!(merged.rank.score, 8);
    assert_eq!(merged.rank.begin, 0);
    assert_eq!(merged.rank.end, 5);
    let chars: Vec<_> = merged.matched_range.char_indices().collect();
    assert_eq!(chars, vec![(0, 0), (1, 0), (4, 1), (5, 1)]);
}

#[test]
fn merge_dedups_and_sorts_overlapping_ranges() {
    let merged = AndEngine::merge_matched_items(vec![
        result(MatchRange::from_char_indices([3, 1]), 1, 1, 3),
        result(MatchRange::from_char_range(1..3), 1, 1, 3),
    ]);
    // Sorted union of {3,1} and {1,2}; char 1 matches both terms and goes to the first.
    let chars: Vec<_> = merged.matched_range.char_indices().collect();
    assert_eq!(chars, vec![(1, 0), (2, 1), (3, 0)]);
}
