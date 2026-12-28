use std::borrow::Cow;
use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{List, Widget};

use super::*;
use crate::SkimItem;

fn renderer(theme: &ColorTheme) -> ItemRenderer<'_> {
    ItemRenderer {
        theme,
        selector_icon: ">",
        multi_select_icon: "*",
        ellipsis: "..",
        container_width: 6,
        wrap: false,
        multiline: None,
        show_score: false,
        show_index: false,
        multi_select: false,
        tabstop: 4,
        no_hscroll: false,
        keep_right: false,
        manual_hscroll: 0,
        skip_to_pattern: None,
        reverse_sub_lines: false,
        highlight_line: false,
    }
}

fn matched_item(text: &str) -> MatchedItem {
    MatchedItem::new(Arc::new(text.to_owned()), 0, 0)
}

fn line_text(line: &Line<'_>) -> String {
    line.spans.iter().map(|span| span.content.as_ref()).collect()
}

fn spans_text(spans: &[Span<'_>]) -> String {
    spans.iter().map(|span| span.content.as_ref()).collect()
}

fn rendered_row_text(item: ListItem<'static>, width: u16) -> String {
    let mut buf = Buffer::empty(Rect::new(0, 0, width, 1));
    List::new(vec![item]).render(buf.area, &mut buf);
    (0..width)
        .map(|x| buf.cell((x, 0)).expect("cell should be inside buffer").symbol())
        .collect::<String>()
}

/// The styled line `render_item` hands to its sub-lines.
fn display_of<'a>(
    renderer: &ItemRenderer<'_>,
    item: &'a MatchedItem,
    matches: Option<&MatchRange>,
    is_current: bool,
) -> Line<'a> {
    item.item.display(DisplayContext {
        score: item.score,
        matches: matches.cloned(),
        container_width: renderer.container_width,
        base_style: renderer.base_style(is_current),
        matched_styles: renderer.theme.matched_styles(is_current),
    })
}

struct DisplayLongerThanText;

impl SkimItem for DisplayLongerThanText {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed("ab")
    }

    fn display(&self, _context: DisplayContext) -> Line<'_> {
        Line::from("abcdefghi")
    }
}

struct DisplayDiffersFromMultilineText;

impl SkimItem for DisplayDiffersFromMultilineText {
    fn text(&self) -> Cow<'_, str> {
        Cow::Borrowed("ab|cd")
    }

    fn display(&self, _context: DisplayContext) -> Line<'_> {
        Line::from("[1] ab|cd")
    }
}

#[test]
fn split_sub_lines_uses_configured_separator() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);

    assert_eq!(renderer.split_sub_lines("alpha|beta"), vec!["alpha|beta"]);

    renderer.multiline = Some("|");
    assert_eq!(
        renderer.split_sub_lines("alpha|beta|gamma"),
        vec!["alpha", "beta", "gamma"]
    );
}

#[test]
fn prefix_spans_uses_state_for_icons_and_first_line_fields() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.multi_select = true;
    renderer.show_score = true;
    renderer.show_index = true;

    let mut item = matched_item("alpha");
    item.score = 42;
    item.index = 7;

    let current_selected = SubLineState {
        is_current: true,
        is_selected: true,
        is_first: true,
        sub_line_start: 0,
        needs_ellipsis: false,
    };
    let continuation = SubLineState {
        is_current: true,
        is_selected: true,
        is_first: false,
        sub_line_start: 0,
        needs_ellipsis: false,
    };

    assert_eq!(
        spans_text(&renderer.prefix_spans(&item, &current_selected)),
        ">*[42] [7] "
    );
    assert_eq!(spans_text(&renderer.prefix_spans(&item, &continuation)), "           ");
}

#[test]
fn prefix_spans_with_highlight_line_resets_prefix_background() {
    // With --highlight-line, the current row's line-level background fills the
    // whole row; the selector/marker prefix columns must reset their bg so they
    // are not painted with the cursor/selected background.
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.highlight_line = true;
    renderer.multi_select = true;

    let item = matched_item("alpha");
    let current = SubLineState {
        is_current: true,
        is_selected: true,
        is_first: true,
        sub_line_start: 0,
        needs_ellipsis: false,
    };

    // The icon/marker text is unchanged; only the background style differs.
    let spans = renderer.prefix_spans(&item, &current);
    assert_eq!(spans_text(&spans), ">*");
    // The selector prefix uses the cursor style with its background reset.
    assert_eq!(spans[0].style.bg, Some(ratatui::style::Color::Reset));
}

#[test]
fn trim_with_ellipsis_reserves_space_for_marker() {
    let theme = ColorTheme::default();
    let renderer = renderer(&theme);
    let line = Line::from(vec![
        Span::styled("abc", Style::default()),
        Span::styled("def", Style::default()),
    ]);

    let trimmed = renderer.trim_with_ellipsis(line, false);

    assert_eq!(spans_text(&trimmed), "abcd..");
}

#[test]
fn continuation_sub_line_content_applies_hscroll() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.manual_hscroll = 2;
    renderer.multiline = Some("|");
    let item = matched_item("xy|abcdefgh");
    let state = SubLineState {
        is_current: false,
        is_selected: false,
        is_first: false,
        sub_line_start: 3,
        needs_ellipsis: false,
    };

    let line = renderer.sub_line_content(&display_of(&renderer, &item, None, false), "abcdefgh", &state, 0, 0);

    assert_eq!(line_text(&line), "..cdef");
}

#[test]
fn first_sub_line_content_keeps_display_longer_than_text() {
    let theme = ColorTheme::default();
    let renderer = renderer(&theme);
    let item = MatchedItem::new(Arc::new(DisplayLongerThanText), 0, 0);

    let state = SubLineState {
        is_current: false,
        is_selected: false,
        is_first: true,
        sub_line_start: 0,
        needs_ellipsis: false,
    };

    let line = renderer.sub_line_content(&display_of(&renderer, &item, None, false), "ab", &state, 0, 0);

    assert_eq!(line_text(&line), "abcd..");
}

#[test]
fn continuation_sub_line_falls_back_to_text_when_display_differs() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.multiline = Some("|");
    let item = MatchedItem::new(Arc::new(DisplayDiffersFromMultilineText), 0, 0);
    let state = SubLineState {
        is_current: false,
        is_selected: false,
        is_first: false,
        sub_line_start: 3,
        needs_ellipsis: false,
    };

    let line = renderer.sub_line_content(&display_of(&renderer, &item, None, false), "cd", &state, 0, 0);

    assert_eq!(line_text(&line), "cd");
}

#[test]
fn wrapped_content_expands_tabs_across_spans_and_multiline_sub_lines() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.wrap = true;
    renderer.multiline = Some("|");
    renderer.manual_hscroll = 3;
    renderer.keep_right = true;
    let text = "界\tb\tend";
    let item = matched_item(text);
    let range = MatchRange::from_char_indices([0, 2]);

    for (tabstop, expected) in [(1, "界 b end"), (2, "界  b end"), (4, "界  b   end")] {
        renderer.tabstop = tabstop;
        for is_first in [true, false] {
            let state = SubLineState {
                is_current: true,
                is_selected: false,
                is_first,
                sub_line_start: 0,
                needs_ellipsis: false,
            };
            let line = renderer.content_line(&display_of(&renderer, &item, Some(&range), true), text, &state, 0, 3);
            assert_eq!(line_text(&line), expected);
            if is_first {
                assert_eq!(line.spans[0].style, theme.current_match());
            }
        }
    }
}

#[test]
fn wrapped_item_renders_expanded_tabs_without_clipping() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.wrap = true;
    let item = matched_item("a\tbcdefgh");
    let range = MatchRange::from_char_range(8..9);
    let mut out = Vec::new();
    renderer.render_item(&item, Some(&range), false, false, 0, 2, 0, &mut out);

    let mut buf = Buffer::empty(Rect::new(0, 0, 8, 2));
    List::new(out).render(buf.area, &mut buf);
    for (y, expected) in [(0, "  a   bc"), (1, "defgh   ")] {
        let text: String = (0..8).map(|x| buf.cell((x, y)).unwrap().symbol()).collect();
        assert_eq!(text, expected);
    }
}

#[test]
fn wrapped_multiline_skip_preserves_ansi_color_on_the_next_line() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.wrap = true;
    renderer.multiline = Some("<>");
    let item = crate::helper::item::DefaultSkimItem::new(
        "é1234567<>\x1b[31muvwxyzABCDE\x1b[0m<>end",
        true,
        &[],
        &[],
        &regex::Regex::new(" ").unwrap(),
    );
    let item = MatchedItem::new(Arc::new(item), 0, 0);
    let mut out = Vec::new();
    assert_eq!(renderer.render_item(&item, None, false, false, 2, 1, 0, &mut out), 1);

    let mut buf = Buffer::empty(Rect::new(0, 0, 8, 1));
    List::new(out).render(buf.area, &mut buf);
    let text: String = (0..8).map(|x| buf.cell((x, 0)).unwrap().symbol()).collect();
    assert_eq!(text, "  uvwxyz");
    assert_eq!(buf.cell((2, 0)).unwrap().fg, Color::Red);
}

#[test]
fn highlight_line_fills_padding_on_all_wrapped_rows_only_when_current() {
    let theme = ColorTheme {
        current: Style::default().bg(Color::Blue),
        ..ColorTheme::default()
    };
    let mut renderer = renderer(&theme);

    for wrap in [false, true] {
        renderer.wrap = wrap;
        for highlight_line in [false, true] {
            renderer.highlight_line = highlight_line;
            for is_current in [false, true] {
                let text = if wrap { "abcdefghijk" } else { "abc" };
                let item = ratatui::widgets::ListItem::new(renderer.text_from_spans(vec![Span::raw(text)], is_current));
                let height = if wrap { 2 } else { 1 };
                let mut buf = Buffer::empty(Rect::new(0, 0, 8, height));
                List::new(vec![item]).render(buf.area, &mut buf);
                let expected = if highlight_line && is_current {
                    Color::Blue
                } else {
                    Color::Reset
                };
                for y in 0..height {
                    assert_eq!(buf.cell((7, y)).unwrap().bg, expected);
                }
            }
        }
    }
}

#[test]
fn calc_hscroll_container_narrower_than_ellipsis_returns_no_shift() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    // ellipsis ".." is width 2; a 1-cell container can't fit it.
    renderer.container_width = 1;
    let (shift, full_width, has_left, has_right) = renderer.calc_hscroll_for_width("hello world", 0, 0, 11);
    assert_eq!(shift, 0);
    assert_eq!(full_width, 11);
    assert!(!has_left);
    assert!(!has_right);
}

#[test]
fn calc_hscroll_keep_right_shifts_to_end() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.container_width = 6;
    renderer.keep_right = true;
    // No match (0,0) + keep_right → shift so the right edge is visible.
    let (shift, _full, _l, _r) = renderer.calc_hscroll_for_width("hello world", 0, 0, 11);
    // full_width(11) - available_width(6) = 5.
    assert_eq!(shift, 5);
}

#[test]
fn calc_hscroll_match_wider_than_available_anchors_at_match_start() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.container_width = 4;
    // Match spans chars 2..10 (width 8) which exceeds the 4-cell container,
    // so the shift anchors at the match start width.
    let (shift, _full, _l, _r) = renderer.calc_hscroll_for_width("abcdefghijkl", 2, 10, 12);
    assert_eq!(shift, 2);
}

#[test]
fn render_item_with_multiline_skip_starts_at_skipped_sub_line() {
    let theme = ColorTheme::default();
    let mut renderer = renderer(&theme);
    renderer.multiline = Some("|");
    renderer.container_width = 20;

    let item = matched_item("first|second|third");
    let mut out = Vec::new();

    let added = renderer.render_item(&item, None, false, false, 1, 10, 0, &mut out);

    assert_eq!(added, 2);
    assert_eq!(rendered_row_text(out.remove(0), 8), "  second");
    assert_eq!(rendered_row_text(out.remove(0), 8), "  third ");
    assert_eq!(out, [] as [ListItem<'_>; 0]);
}
