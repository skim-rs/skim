use super::*;
use ratatui::style::{Color, Style};

fn span(start: usize, end: usize, group: u16) -> MatchSpan {
    MatchSpan { start, end, group }
}

#[test]
fn char_indices_are_sorted_deduped_and_merged_into_runs() {
    let range = MatchRange::from_char_indices([5, 1, 2, 2, 3, 7]);
    assert_eq!(range.spans(), &[span(1, 4, 0), span(5, 6, 0), span(7, 8, 0)]);
    assert_eq!(range.bounds(), Some((1, 8)));
}

#[test]
fn empty_inputs_give_an_empty_range() {
    assert!(MatchRange::from_char_indices([]).is_empty());
    assert!(MatchRange::from_char_range(3..3).is_empty());
    assert!(MatchRange::from_byte_range("abc", 0..0).is_empty());
    assert!(MatchRange::from_byte_range("abc", 5..9).is_empty());
    assert!(MatchRange::default().bounds().is_none());
}

#[test]
fn byte_range_is_converted_to_chars() {
    // "é" is 2 bytes: bytes 3..6 of "héllo" are "ll" (chars 2..4)
    assert_eq!(MatchRange::from_byte_range("héllo", 3..5).spans(), &[span(2, 4, 0)]);
    // a range covering "é" and "l"
    assert_eq!(MatchRange::from_byte_range("héllo", 1..4).spans(), &[span(1, 3, 0)]);
    // the end is clamped to the text
    assert_eq!(MatchRange::from_byte_range("abc", 1..99).spans(), &[span(1, 3, 0)]);
    // a start inside "é" begins at the next char
    assert_eq!(MatchRange::from_byte_range("héllo", 2..4).spans(), &[span(2, 3, 0)]);
}

#[test]
fn collect_tags_each_term_with_its_group() {
    let range: MatchRange = [
        MatchRange::from_char_range(0..2),
        MatchRange::from_char_indices([4, 6]),
        MatchRange::from_char_range(2..3),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        range.spans(),
        &[span(0, 2, 0), span(2, 3, 2), span(4, 5, 1), span(6, 7, 1)]
    );
}

#[test]
fn collect_gives_overlaps_to_the_lowest_group() {
    let range: MatchRange = [MatchRange::from_char_range(2..4), MatchRange::from_char_range(0..6)]
        .into_iter()
        .collect();
    assert_eq!(range.spans(), &[span(0, 2, 1), span(2, 4, 0), span(4, 6, 1)]);
}

#[test]
fn collect_of_one_range_keeps_it_as_is() {
    let inner: MatchRange = [MatchRange::from_char_range(0..1), MatchRange::from_char_range(3..4)]
        .into_iter()
        .collect();
    let outer: MatchRange = std::iter::once(inner.clone()).collect();
    assert_eq!(outer, inner);
    assert!(std::iter::empty::<MatchRange>().collect::<MatchRange>().is_empty());
}

#[test]
fn offset_and_map_chars() {
    let range = MatchRange::from_char_indices([0, 1, 4]).offset(2);
    assert_eq!(range.spans(), &[span(2, 4, 0), span(6, 7, 0)]);

    // drop char 3, squash everything after it
    let mapped = range.map_chars(|i| match i {
        3 => None,
        i if i > 3 => Some(i - 1),
        i => Some(i),
    });
    assert_eq!(mapped.spans(), &[span(2, 3, 0), span(5, 6, 0)]);
}

#[test]
fn char_indices_iterates_with_groups() {
    let range: MatchRange = [MatchRange::from_char_range(0..2), MatchRange::from_char_range(3..4)]
        .into_iter()
        .collect();
    assert_eq!(range.char_indices().collect::<Vec<_>>(), vec![(0, 0), (1, 0), (3, 1)]);
}

#[test]
fn highlight_splits_spans_at_run_edges() {
    let red = Style::default().fg(Color::Red);
    let blue = Style::default().fg(Color::Blue);
    let range: MatchRange = [MatchRange::from_char_range(1..3), MatchRange::from_char_range(4..5)]
        .into_iter()
        .collect();
    let line = highlight(
        [Span::styled("abc", red), Span::styled("déf", blue)],
        &range,
        |s| s,
        |_, group| Style::default().bg(Color::Indexed(u8::try_from(group).unwrap())),
    );
    let got: Vec<(String, Style)> = line.spans.iter().map(|s| (s.content.to_string(), s.style)).collect();
    let g = |n| Style::default().bg(Color::Indexed(n));
    assert_eq!(
        got,
        vec![
            ("a".into(), red),
            ("bc".into(), g(0)),
            ("d".into(), blue),
            ("é".into(), g(1)),
            ("f".into(), blue),
        ]
    );
}

#[test]
fn highlight_keeps_unsplit_and_empty_spans() {
    let line = highlight(
        [Span::raw(""), Span::raw("abc")],
        &MatchRange::from_char_range(0..3),
        |s| s,
        |s, _| s.fg(Color::Green),
    );
    assert_eq!(line.spans.len(), 2);
    assert_eq!(line.spans[0].content, "");
    assert_eq!(line.spans[1].content, "abc");
    assert_eq!(line.spans[1].style.fg, Some(Color::Green));
    assert!(matches!(line.spans[1].content, std::borrow::Cow::Borrowed(_)));
}

#[test]
fn highlight_ignores_matches_past_the_text() {
    let line = highlight(
        [Span::raw("ab")],
        &MatchRange::from_char_indices([1, 5]),
        |s| s,
        |s, _| s.fg(Color::Green),
    );
    let got: Vec<_> = line.spans.iter().map(|s| (s.content.to_string(), s.style.fg)).collect();
    assert_eq!(got, vec![("a".into(), None), ("b".into(), Some(Color::Green))]);
}

#[test]
fn collect_merges_long_ranges_without_expanding_them() {
    let range: MatchRange = [
        MatchRange::from_char_range(0..1_000_000),
        MatchRange::from_char_range(0..1_000_000),
    ]
    .into_iter()
    .collect();
    assert_eq!(range.spans(), &[span(0, 1_000_000, 0)]);
}

#[test]
fn collect_handles_nested_and_adjacent_terms() {
    // term 1 covers everything, terms 0 and 2 sit inside it; 3 is adjacent to the end
    let range: MatchRange = [
        MatchRange::from_char_range(2..4),
        MatchRange::from_char_range(0..8),
        MatchRange::from_char_indices([3, 4, 5]),
        MatchRange::from_char_range(8..9),
    ]
    .into_iter()
    .collect();
    // term 2 (chars 3..6) is hidden by term 0 on char 3 and by term 1 on 4..6
    assert_eq!(
        range.spans(),
        &[span(0, 2, 1), span(2, 4, 0), span(4, 8, 1), span(8, 9, 3)]
    );
}
