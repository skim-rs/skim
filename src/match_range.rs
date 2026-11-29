//! Highlighted parts of a matched item.
//!
//! A [`MatchRange`] is a list of [`MatchSpan`]s: runs of highlighted chars, each
//! tagged with the query term (its `group`) that matched them. Engines build one
//! with the `from_*` constructors; combinators (AND, split) merge the results of
//! their sub-engines with [`FromIterator`], which tags the i-th result with group
//! `i`. Renderers read it with [`MatchRange::spans`] or [`highlight`].

use std::collections::BTreeMap;
use std::ops::Range;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

/// A run of highlighted chars `[start, end)` and the query term it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MatchSpan {
    /// Index of the first highlighted char.
    pub start: usize,
    /// Index of the char after the last highlighted one.
    pub end: usize,
    /// Index of the query term that matched this run (0 for single-term queries).
    pub group: u16,
}

/// Highlighted parts of an item, in char indices.
///
/// The spans are sorted, non-empty and non-overlapping, and adjacent spans of the same
/// group are merged. An empty `MatchRange` highlights nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MatchRange(Vec<MatchSpan>);

impl MatchRange {
    /// Highlights the given char indices. They need not be sorted or unique.
    pub fn from_char_indices(indices: impl IntoIterator<Item = usize>) -> Self {
        Self::from_grouped_chars(indices.into_iter().map(|i| (i, 0)))
    }

    /// Highlights the chars in `range`.
    #[must_use]
    pub fn from_char_range(range: Range<usize>) -> Self {
        if range.is_empty() {
            return Self::default();
        }
        Self(vec![MatchSpan {
            start: range.start,
            end: range.end,
            group: 0,
        }])
    }

    /// Highlights the chars of `text` that start in the byte range `range`.
    ///
    /// Bounds that are not on a char boundary, or past the end of `text`, are tolerated.
    #[must_use]
    pub fn from_byte_range(text: &str, range: Range<usize>) -> Self {
        if range.is_empty() {
            return Self::default();
        }
        let mut start = None;
        let mut end = 0;
        for (char_idx, (byte_idx, _)) in text.char_indices().enumerate() {
            if byte_idx >= range.end {
                break;
            }
            if byte_idx >= range.start && start.is_none() {
                start = Some(char_idx);
            }
            end = char_idx + 1;
        }
        start.map_or_else(Self::default, |start| Self::from_char_range(start..end))
    }

    /// Builds from `(char index, group)` pairs. Where pairs share a char, the lowest group wins.
    pub fn from_grouped_chars(chars: impl IntoIterator<Item = (usize, u16)>) -> Self {
        let mut chars: Vec<(usize, u16)> = chars.into_iter().collect();
        chars.sort_unstable();
        chars.dedup_by_key(|&mut (idx, _)| idx);

        let mut spans: Vec<MatchSpan> = Vec::new();
        for (idx, group) in chars {
            match spans.last_mut() {
                Some(last) if last.end == idx && last.group == group => last.end += 1,
                _ => spans.push(MatchSpan {
                    start: idx,
                    end: idx + 1,
                    group,
                }),
            }
        }
        Self(spans)
    }

    /// The highlighted runs, sorted by position.
    #[must_use]
    pub fn spans(&self) -> &[MatchSpan] {
        &self.0
    }

    /// Every highlighted char index with its group, in ascending order.
    pub fn char_indices(&self) -> impl Iterator<Item = (usize, u16)> + '_ {
        self.0.iter().flat_map(|s| (s.start..s.end).map(move |i| (i, s.group)))
    }

    /// The first highlighted char and the char after the last one, if any.
    #[must_use]
    pub fn bounds(&self) -> Option<(usize, usize)> {
        Some((self.0.first()?.start, self.0.last()?.end))
    }

    /// Whether nothing is highlighted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Shifts every span `chars` chars to the right.
    #[must_use]
    pub fn offset(mut self, chars: usize) -> Self {
        for span in &mut self.0 {
            span.start += chars;
            span.end += chars;
        }
        self
    }

    /// Moves every highlighted char to `f(index)`, dropping it when `f` returns `None`.
    #[must_use]
    pub fn map_chars(&self, f: impl Fn(usize) -> Option<usize>) -> Self {
        Self::from_grouped_chars(self.char_indices().filter_map(|(i, g)| Some((f(i)?, g))))
    }

    /// Replaces the group of every span by `f(group)`.
    #[must_use]
    pub fn map_groups(self, f: impl Fn(u16) -> u16) -> Self {
        Self::from_spans(self.0.into_iter().map(|span| MatchSpan {
            group: f(span.group),
            ..span
        }))
    }

    /// Builds from spans in any order, keeping their groups. Where spans overlap, the
    /// lowest group wins; empty spans are ignored.
    pub fn from_spans(spans: impl IntoIterator<Item = MatchSpan>) -> Self {
        // Sweep over the span boundaries, keeping the groups covering the current position:
        // each segment between two boundaries goes to the lowest of them.
        let mut events: Vec<(usize, bool, u16)> = Vec::new();
        for span in spans.into_iter().filter(|s| s.start < s.end) {
            events.push((span.start, true, span.group));
            events.push((span.end, false, span.group));
        }
        events.sort_unstable();

        let mut active: BTreeMap<u16, usize> = BTreeMap::new();
        let mut merged: Vec<MatchSpan> = Vec::new();
        let mut events = events.into_iter().peekable();
        while let Some(&(pos, _, _)) = events.peek() {
            while let Some((_, is_start, group)) = events.next_if(|e| e.0 == pos) {
                let count = active.entry(group).or_default();
                if is_start {
                    *count += 1;
                } else {
                    *count -= 1;
                    if *count == 0 {
                        active.remove(&group);
                    }
                }
            }
            let (Some((&group, _)), Some(&(end, _, _))) = (active.first_key_value(), events.peek()) else {
                continue;
            };
            match merged.last_mut() {
                Some(last) if last.end == pos && last.group == group => last.end = end,
                _ => merged.push(MatchSpan { start: pos, end, group }),
            }
        }
        Self(merged)
    }
}

/// Merges the results of the terms of a query: the i-th range gets group `i`.
/// Where terms overlap, the lowest one wins.
impl FromIterator<MatchRange> for MatchRange {
    fn from_iter<I: IntoIterator<Item = MatchRange>>(iter: I) -> Self {
        let mut ranges = iter.into_iter();
        let Some(first) = ranges.next() else {
            return Self::default();
        };
        let Some(second) = ranges.next() else {
            return first;
        };
        Self::from_spans(
            [first, second]
                .into_iter()
                .chain(ranges)
                .enumerate()
                .flat_map(|(group, range)| {
                    let group = u16::try_from(group).unwrap_or(u16::MAX);
                    range.0.into_iter().map(move |span| MatchSpan { group, ..span })
                }),
        )
    }
}

/// Applies `range` to styled `spans`, splitting them at the edges of the highlighted runs.
///
/// Char indices count across all `spans`. Each output span gets `plain(style)` or
/// `matched(style, group)`, where `style` is the style of the input span it comes from.
pub fn highlight<'a>(
    spans: impl IntoIterator<Item = Span<'a>>,
    range: &MatchRange,
    plain: impl Fn(Style) -> Style,
    matched: impl Fn(Style, u16) -> Style,
) -> Line<'a> {
    let style_for = |style: Style, group: Option<u16>| group.map_or_else(|| plain(style), |g| matched(style, g));

    let mut out = Vec::new();
    let mut runs = range.spans().iter().peekable();
    let mut pos = 0usize;
    for span in spans {
        // Split `span` into (start byte, group) segments.
        let mut segments: Vec<(usize, Option<u16>)> = Vec::new();
        for (byte_idx, _) in span.content.char_indices() {
            while runs.next_if(|r| r.end <= pos).is_some() {}
            let group = runs.peek().filter(|r| r.start <= pos).map(|r| r.group);
            if segments.last().is_none_or(|&(_, g)| g != group) {
                segments.push((byte_idx, group));
            }
            pos += 1;
        }

        match segments.as_slice() {
            // Empty or unsplit span: keep its content as is.
            [] => out.push(Span::styled(span.content, plain(span.style))),
            [(_, group)] => {
                let style = style_for(span.style, *group);
                out.push(Span::styled(span.content, style));
            }
            _ => {
                let len = span.content.len();
                for (i, &(start, group)) in segments.iter().enumerate() {
                    let end = segments.get(i + 1).map_or(len, |s| s.0);
                    out.push(Span::styled(
                        span.content[start..end].to_string(),
                        style_for(span.style, group),
                    ));
                }
            }
        }
    }
    Line::from(out)
}

#[cfg(test)]
#[path = "match_range_tests.rs"]
mod tests;
