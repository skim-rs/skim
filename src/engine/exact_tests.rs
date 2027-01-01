use super::*;

fn engine(query: &str, param: ExactMatchingParam) -> ExactEngine {
    ExactEngine::builder(query, param).build()
}

#[test]
fn case_respect_is_sensitive() {
    let e = engine(
        "Foo",
        ExactMatchingParam {
            case: CaseMatching::Respect,
            ..Default::default()
        },
    );
    assert!(e.match_item(&"a Foo b".to_string()).is_some());
    assert!(e.match_item(&"a foo b".to_string()).is_none());
}

#[test]
fn case_ignore_is_insensitive() {
    let e = engine(
        "Foo",
        ExactMatchingParam {
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );
    assert!(e.match_item(&"a foo b".to_string()).is_some());
    assert!(e.match_item(&"a FOO b".to_string()).is_some());
}

#[test]
fn case_smart_uppercase_query_is_sensitive() {
    let e = engine(
        "Foo",
        ExactMatchingParam {
            case: CaseMatching::Smart,
            ..Default::default()
        },
    );
    assert!(e.match_item(&"Foo".to_string()).is_some());
    assert!(e.match_item(&"foo".to_string()).is_none());
}

#[test]
fn prefix_and_postfix_anchors() {
    let prefix = engine(
        "foo",
        ExactMatchingParam {
            prefix: true,
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );
    assert!(prefix.match_item(&"foobar".to_string()).is_some());
    assert!(prefix.match_item(&"barfoo".to_string()).is_none());

    let postfix = engine(
        "foo",
        ExactMatchingParam {
            postfix: true,
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );
    assert!(postfix.match_item(&"barfoo".to_string()).is_some());
    assert!(postfix.match_item(&"foobar".to_string()).is_none());
}

#[test]
fn inverse_match_excludes_query() {
    let e = engine(
        "foo",
        ExactMatchingParam {
            inverse: true,
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );
    // Inverse: items WITHOUT the query match.
    assert!(e.match_item(&"bar".to_string()).is_some());
    assert!(e.match_item(&"foo".to_string()).is_none());
}

/// An item exposing explicit matching ranges, as `--nth` produces.
struct RangedItem {
    text: String,
    ranges: Vec<(usize, usize)>,
}

impl SkimItem for RangedItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed(&self.text)
    }

    fn get_matching_ranges(&self) -> Option<&[(usize, usize)]> {
        Some(&self.ranges)
    }
}

#[test]
fn inverse_match_checks_every_matching_range() {
    // `--nth 1,2` over "foo bar" yields two ranges: "foo" and "bar".  An inverse
    // query `!foo` must reject the item because one of the ranges contains "foo",
    // even though the *first* range scanned may not.
    let e = engine(
        "foo",
        ExactMatchingParam {
            inverse: true,
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );

    let foo_in_first_range = RangedItem {
        text: "foo bar".to_string(),
        ranges: vec![(0, 3), (4, 7)],
    };
    assert!(
        e.match_item(&foo_in_first_range).is_none(),
        "item whose first field contains the query must not match an inverse query"
    );

    let foo_in_second_range = RangedItem {
        text: "bar foo".to_string(),
        ranges: vec![(0, 3), (4, 7)],
    };
    assert!(
        e.match_item(&foo_in_second_range).is_none(),
        "item whose second field contains the query must not match an inverse query"
    );

    let no_foo = RangedItem {
        text: "bar baz".to_string(),
        ranges: vec![(0, 3), (4, 7)],
    };
    assert!(
        e.match_item(&no_foo).is_some(),
        "item where no field contains the query must match an inverse query"
    );
}

#[test]
fn inverse_match_with_no_matching_range_does_not_match() {
    // Every `--nth` index out of range leaves the item with no range at all;
    // there is nothing to match against, so the item stays unmatched.
    let e = engine(
        "foo",
        ExactMatchingParam {
            inverse: true,
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );
    let item = RangedItem {
        text: "bar baz".to_string(),
        ranges: vec![],
    };
    assert!(e.match_item(&item).is_none());
}

#[test]
fn empty_query_matches_everything() {
    let e = engine("", ExactMatchingParam::default());
    let result = e.match_item(&"anything".to_string()).unwrap();
    assert_eq!(result.matched_range, MatchRange::default());
}

#[test]
fn display_shows_query_and_inverse_marker() {
    let plain = engine(
        "foo",
        ExactMatchingParam {
            case: CaseMatching::Respect,
            ..Default::default()
        },
    );
    assert_eq!(format!("{plain}"), "(Exact|foo)");

    let inverse = engine(
        "foo",
        ExactMatchingParam {
            inverse: true,
            case: CaseMatching::Respect,
            ..Default::default()
        },
    );
    assert!(format!("{inverse}").starts_with("(Exact|!"));
}

#[test]
fn rank_offsets_and_score_count_chars_not_bytes() {
    let e = engine(
        "foo",
        ExactMatchingParam {
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );
    // "éééééfoo/bar": "foo" sits at byte range 10..13, char range 5..8.
    let item = "éééééfoo/bar".to_string();
    let res = e.match_item(&item).unwrap();
    assert_eq!(e.match_rank(&item), Some(res.rank));
    assert_eq!((res.rank.begin, res.rank.end, res.rank.score), (5, 8, 3));
    assert_eq!(res.matched_range, MatchRange::from_char_range(5..8));

    // With `--nth` starting after a multi-byte prefix ("世 foo": byte range 4..7 is char 2..5).
    let ranged = RangedItem {
        text: "世 foo".to_string(),
        ranges: vec![(4, 7)],
    };
    let res = e.match_item(&ranged).unwrap();
    assert_eq!(e.match_rank(&ranged), Some(res.rank));
    assert_eq!((res.rank.begin, res.rank.end, res.rank.score), (2, 5, 3));
    assert_eq!(res.matched_range, MatchRange::from_char_range(2..5));

    // Case-folded multi-byte char ('K' U+212A is 3 bytes, 1 char) must score the same as 'k'.
    let k = engine(
        "k",
        ExactMatchingParam {
            case: CaseMatching::Ignore,
            ..Default::default()
        },
    );
    let ascii = k.match_item(&"k".to_string()).unwrap();
    let kelvin = k.match_item(&"\u{212a}".to_string()).unwrap();
    assert_eq!(kelvin.rank.score, ascii.rank.score);
    assert_eq!((kelvin.rank.begin, kelvin.rank.end), (0, 1));
}
