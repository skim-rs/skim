use super::*;

/// The concatenated text of every span in a line.
fn line_text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// The concatenated text of only the highlighted spans.
fn highlighted_text(line: &Line, matched: Style) -> String {
    line.spans
        .iter()
        .filter(|s| s.style == matched)
        .map(|s| s.content.as_ref())
        .collect()
}

fn ctx(matches: MatchRange) -> DisplayContext {
    let matched_style = Style::default().fg(ratatui::style::Color::Red);
    DisplayContext {
        matches: Some(matches),
        matched_styles: [matched_style].into(),
        ..Default::default()
    }
}

#[test]
fn to_line_char_indices_highlights_individual_chars() {
    let context = ctx(MatchRange::from_char_indices([0, 2]));
    let matched = context.base_style.patch(context.matched_style());
    let line = context.clone().to_line(Cow::Borrowed("abcd"));
    assert_eq!(line_text(&line), "abcd");
    assert_eq!(highlighted_text(&line, matched), "ac");
}

#[test]
fn to_line_char_range_highlights_span() {
    let context = ctx(MatchRange::from_char_range(1..3));
    let matched = context.base_style.patch(context.matched_style());
    let line = context.clone().to_line(Cow::Borrowed("abcd"));
    assert_eq!(line_text(&line), "abcd");
    assert_eq!(highlighted_text(&line, matched), "bc");
}

#[test]
fn to_line_byte_range_highlights_span() {
    let context = ctx(MatchRange::from_byte_range("abcd", 1..3));
    let matched = context.base_style.patch(context.matched_style());
    let line = context.clone().to_line(Cow::Borrowed("abcd"));
    assert_eq!(line_text(&line), "abcd");
    assert_eq!(highlighted_text(&line, matched), "bc");
}

#[test]
fn to_line_none_has_no_highlight() {
    let context = ctx(MatchRange::default());
    let line = context.to_line(Cow::Borrowed("abcd"));
    assert_eq!(line_text(&line), "abcd");
    assert_eq!(line.spans.len(), 1);
}

#[test]
fn typos_from_usize() {
    assert_eq!(Typos::from(0), Typos::Disabled);
    assert_eq!(Typos::from(3), Typos::Fixed(3));
}

#[test]
fn as_any_downcasts_mutably() {
    let mut value: String = "hello".to_string();
    // Immutable downcast via the blanket `AsAny` impl.
    assert!(value.as_any().downcast_ref::<String>().is_some());
    // Mutable downcast exercises `as_any_mut`.
    let s = value.as_any_mut().downcast_mut::<String>().unwrap();
    s.push_str(" world");
    assert_eq!(value, "hello world");
}
/// Option 15 must be mimalloc's purge delay: in mimalloc v3 it is the only
/// option with a default of 1000 (ms). Catches a renumbering on update.
#[test]
fn allocator_purge_delay_is_set() {
    // The override keeps the value of the environment.
    if std::env::var_os("MIMALLOC_PURGE_DELAY").is_some() {
        return;
    }
    // SAFETY: plain FFI calls.
    let before = unsafe { crate::mi_option_get(crate::MI_OPTION_PURGE_DELAY) };
    // Another test in this process may have set it already.
    assert!(before == 1000 || before == 10, "unexpected option value {before}");
    crate::set_allocator_purge_delay();
    assert_eq!(unsafe { crate::mi_option_get(crate::MI_OPTION_PURGE_DELAY) }, 10);
}

#[test]
fn to_line_styles_each_term_with_its_own_style() {
    let red = Style::default().fg(ratatui::style::Color::Red);
    let blue = Style::default().fg(ratatui::style::Color::Blue);
    let matches: MatchRange = [
        MatchRange::from_char_range(0..1),
        MatchRange::from_char_range(2..3),
        MatchRange::from_char_range(4..5),
    ]
    .into_iter()
    .collect();
    let context = DisplayContext {
        matches: Some(matches),
        matched_styles: [red, blue].into(),
        ..Default::default()
    };
    let line = context.to_line(Cow::Borrowed("abcde"));
    let styled: Vec<(String, Style)> = line.spans.iter().map(|s| (s.content.to_string(), s.style)).collect();
    // three terms over two styles: the third one cycles back to the first style
    assert_eq!(
        styled,
        vec![
            ("a".into(), red),
            ("b".into(), Style::default()),
            ("c".into(), blue),
            ("d".into(), Style::default()),
            ("e".into(), red),
        ]
    );
}

#[test]
fn display_context_matched_style_accessors() {
    let red = Style::default().fg(ratatui::style::Color::Red);
    let blue = Style::default().fg(ratatui::style::Color::Blue);
    let mut context = DisplayContext::default();
    assert_eq!(context.matched_style(), Style::default());
    assert_eq!(context.matched_style_for(3), Style::default());

    context.set_matched_style(red);
    assert_eq!(&*context.matched_styles, &[red]);
    context.matched_styles = [red, blue].into();
    context.set_matched_style(blue);
    assert_eq!(&*context.matched_styles, &[blue, blue]);
    assert_eq!(context.matched_style_for(1), blue);
}

#[test]
fn display_context_default_values() {
    let context = DisplayContext::default();
    assert_eq!(context.score, 0);
    assert!(context.matches.is_none());
    assert_eq!(context.container_width, 80);
    assert_eq!(context.base_style, Style::default());
    assert_eq!(&*context.matched_styles, &[Style::default()]);
}
