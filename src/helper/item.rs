//! Skim item helpers
//! Including the `DefaultSkimItem`
use crate::field::{FieldRange, get_field_ranges, parse_matching_fields, parse_transform_fields};
use crate::tui::util::merge_styles;
use crate::{DisplayContext, MatchRange, SkimItem};
use ansi_to_tui::IntoText;
use ratatui::text::{Line, Span};
use regex::Regex;
use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

//------------------------------------------------------------------------------
/// An item will store everything that one line input will need to be operated and displayed.
///
/// What's special about an item?
/// The simplest version of an item is a line of string, but things are getting more complex:
/// - The conversion of lower/upper case is slow in rust, because it involds unicode.
/// - We may need to interpret the ANSI codes in the text.
/// - The text can be transformed and limited while searching.
///
/// About the ANSI, we made assumption that it is linewise, that means no ANSI codes will affect
/// more than one line.
#[derive(Debug)]
pub struct DefaultSkimItem {
    /// The text that will be shown on screen.
    text: ItemText,

    /// Metadata containing miscellaneous fields when special options are used
    metadata: Option<Box<DefaultSkimItemMetadata>>,
}

enum ItemText {
    Owned(Box<str>),
    Pooled(Arc<TextPage>, usize),
}

impl std::ops::Deref for ItemText {
    type Target = str;

    fn deref(&self) -> &str {
        match self {
            Self::Owned(text) => text,
            Self::Pooled(page, index) => &page.text[page.offset(*index)..page.offset(*index + 1)],
        }
    }
}

impl std::fmt::Debug for ItemText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

/// Store the UTF-8 bytes together and one end offset per line.
#[derive(Clone, Default)]
pub(crate) struct TextPage {
    // Copy-on-write preserves the identity of rows already on the page.
    identity: Arc<()>,
    text: String,
    ends: Vec<u32>,
}

impl TextPage {
    fn offset(&self, index: usize) -> usize {
        if index == 0 { 0 } else { self.ends[index - 1] as usize }
    }

    pub(crate) fn from_lines<'a>(lines: impl Iterator<Item = &'a str>, bytes: usize) -> Self {
        let mut text = String::with_capacity(bytes);
        let mut ends = Vec::new();
        for line in lines {
            text.push_str(line);
            ends.push(u32::try_from(text.len()).expect("reader chunk fits in u32"));
        }
        Self {
            text,
            ends,
            ..Self::default()
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.ends.len()
    }

    /// Keep the original items if combining large chunks would overflow an offset.
    pub(crate) fn try_extend(&mut self, source: &Self, range: std::ops::Range<usize>) -> bool {
        let start = source.offset(range.start);
        let text = &source.text[start..source.offset(range.end)];
        let base = self.text.len();
        if base > u32::MAX as usize - text.len() {
            return false;
        }
        self.text.push_str(text);
        self.ends.extend(
            source.ends[range]
                .iter()
                .map(|end| u32::try_from(base + (*end as usize - start)).expect("checked page size")),
        );
        true
    }

    pub(crate) fn item(self: &Arc<Self>, index: usize) -> DefaultSkimItem {
        DefaultSkimItem {
            text: ItemText::Pooled(Arc::clone(self), index),
            metadata: None,
        }
    }
}

#[derive(Debug)]
struct AnsiText {
    stripped: Box<str>,
    // Only library callers of `ansi_info` need the source position of each character.
    positions: OnceLock<Vec<(usize, usize)>>,
}

type FieldRanges = Box<[(usize, usize)]>;

/// Additional metadata for a `SkimItem`
#[derive(Debug, Default)]
pub struct DefaultSkimItemMetadata {
    /// The text that will be output when user press `enter`
    /// `Some(..)` => the original input is transformed, could not output `text` directly
    /// `None` => that it is safe to output `text` directly
    orig_text: Option<Box<str>>,

    ansi: Option<AnsiText>,

    /// The ranges on which to perform matching
    matching_ranges: Option<FieldRanges>,

    /// Byte ranges (in the display/matching text) of fields hidden via `--hide-nth`.
    /// Characters inside these ranges are removed from the rendered line and ignored
    /// for match highlighting and horizontal scrolling, but remain part of the text
    /// used for matching so they stay searchable.
    hidden_ranges: Option<FieldRanges>,

    /// Whether the item should be disabled or not
    disabled: bool,
}

impl DefaultSkimItem {
    pub(crate) fn same_pooled_row(&self, other: &Self) -> bool {
        matches!((&self.text, &other.text), (ItemText::Pooled(a, i), ItemText::Pooled(b, j))
            if i == j && Arc::ptr_eq(&a.identity, &b.identity))
    }

    /// Create a new `DefaultSkimItem` from text
    #[must_use]
    pub fn new(
        orig_text: &str,
        ansi_enabled: bool,
        trans_fields: &[FieldRange],
        matching_fields: &[FieldRange],
        delimiter: &Regex,
    ) -> Self {
        let using_transform_fields = !trans_fields.is_empty();
        let contains_ansi = Self::contains_ansi_escape(orig_text);

        //        transformed | ANSI             | output
        //------------------------------------------------------
        //                    +- T -> trans+ANSI | ANSI
        //                    |                  |
        //      +- T -> trans +- F -> trans      | orig
        // orig |                                |
        //      +- F -> orig  +- T -> ANSI     ==| ANSI
        //                    |                  |
        //                    +- F -> orig       | orig

        let (mut orig_text, mut temp_text) = match (using_transform_fields, ansi_enabled) {
            (true, true) => {
                let transformed = parse_transform_fields(delimiter, orig_text, trans_fields);
                (Some(orig_text.into()), transformed.into_boxed_str())
            }
            (true, false) => {
                let transformed = parse_transform_fields(delimiter, &escape_ansi(orig_text), trans_fields);
                (Some(orig_text.into()), transformed.into_boxed_str())
            }
            (false, false) if contains_ansi => (None, escape_ansi(orig_text).into()),
            (false, true | false) => (None, Box::from(orig_text)),
        };

        // Keep track of whether we have null bytes for special handling
        let has_null_bytes = memchr::memchr(b'\0', temp_text.as_bytes()).is_some();

        // Keep null bytes for output, but not for display or matching.
        if has_null_bytes {
            let cleaned = temp_text.replace('\0', "").into_boxed_str();
            orig_text.get_or_insert(temp_text);
            temp_text = cleaned;
        }

        let ansi = (ansi_enabled && contains_ansi).then(|| AnsiText {
            stripped: strip_ansi_text(&temp_text).into_boxed_str(),
            positions: OnceLock::new(),
        });

        // Calculate matching ranges on text WITHOUT null bytes (after stripping)
        // This ensures the byte positions match the actual text used for matching
        let matching_ranges = if matching_fields.is_empty() {
            None
        } else {
            // Use stripped text for matching ranges when ANSI is enabled
            let text_for_matching = ansi.as_ref().map_or(temp_text.as_ref(), |a| a.stripped.as_ref());

            // Parse the original text with null bytes to determine field boundaries
            // Then extract those fields, strip null bytes, and recalculate positions
            // When has_null_bytes is true, orig_text was set to Some above, so unwrap is safe.
            let orig_text_for_fields = if has_null_bytes {
                orig_text.as_deref().unwrap_or(text_for_matching)
            } else {
                text_for_matching
            };

            if has_null_bytes {
                // Extract each field from the original text (with null bytes)
                // then strip null bytes and build new ranges in the cleaned text
                let mut adjusted_ranges = Vec::new();

                for field in matching_fields {
                    // Get the field text from original (with null bytes)
                    if let Some(field_text) = crate::field::get_string_by_field(delimiter, orig_text_for_fields, field)
                    {
                        // Strip null bytes from this field
                        let cleaned_field = field_text.replace('\0', "");

                        // Find this cleaned field in the cleaned full text
                        if let Some(pos) = text_for_matching.find(&cleaned_field) {
                            adjusted_ranges.push((pos, pos + cleaned_field.len()));
                        }
                    }
                }
                Some(adjusted_ranges)
            } else {
                Some(get_field_ranges(delimiter, text_for_matching, matching_fields, false))
            }
        };

        let metadata = (orig_text.is_some() || ansi.is_some() || matching_ranges.is_some()).then(|| {
            Box::new(DefaultSkimItemMetadata {
                orig_text,
                ansi,
                matching_ranges: matching_ranges.map(Vec::into_boxed_slice),
                ..Default::default()
            })
        });

        DefaultSkimItem {
            text: ItemText::Owned(temp_text),
            metadata,
        }
    }

    /// Builder-style setter for the fields hidden from display (via `--hide-nth`).
    ///
    /// The fields are resolved against the item's display/matching text — which is
    /// exactly what [`text()`](Self::text) returns (the ANSI-stripped text under
    /// `--ansi`, otherwise the raw text) — so this must be called after construction.
    /// The requested fields stay part of `text()` (and therefore searchable); they are
    /// only removed from the rendered line and ignored for highlighting and hscroll.
    ///
    /// A no-op when `hidden_fields` is empty or resolves to no ranges.
    #[must_use]
    pub fn hidden_fields(mut self, hidden_fields: &[FieldRange], delimiter: &Regex) -> Self {
        if hidden_fields.is_empty() {
            return self;
        }
        // Resolve the ranges before touching `self.metadata`; the `text()` borrow must
        // end before the mutable borrow below.
        let ranges = {
            let text = self.text();
            normalize_ranges(&parse_matching_fields(delimiter, text.as_ref(), hidden_fields))
        };
        if !ranges.is_empty() {
            self.metadata.get_or_insert_default().hidden_ranges = Some(ranges.into_boxed_slice());
        }
        self
    }

    fn contains_ansi_escape(s: &str) -> bool {
        memchr::memchr(b'\x1b', s.as_bytes()).is_some()
    }

    /// Mark the item as disabled
    pub fn disable(&mut self) {
        self.metadata.get_or_insert_default().disabled = true;
    }

    /// Getter for `stripped_text` stored in the metadata
    #[must_use]
    pub fn stripped_text(&self) -> Option<&str> {
        Some(&self.metadata.as_ref()?.ansi.as_ref()?.stripped)
    }

    /// Getter for `orig_text` stored in metadata
    #[must_use]
    pub fn orig_text(&self) -> Option<&str> {
        self.metadata.as_ref()?.orig_text.as_deref()
    }

    /// Source byte and character positions for each stripped character, computed on first use.
    #[must_use]
    pub fn ansi_info(&self) -> Option<&Vec<(usize, usize)>> {
        let ansi = self.metadata.as_ref()?.ansi.as_ref()?;
        Some(
            ansi.positions
                .get_or_init(|| visible_chars(&self.text).map(|(_, pos)| pos).collect()),
        )
    }

    /// Getter for `matching_ranges` stored in metadata
    #[must_use]
    pub fn matching_ranges(&self) -> Option<&[(usize, usize)]> {
        self.metadata.as_ref()?.matching_ranges.as_deref()
    }

    /// Getter for `hidden_ranges` stored in metadata
    #[must_use]
    pub fn hidden_ranges(&self) -> Option<&[(usize, usize)]> {
        self.metadata.as_ref()?.hidden_ranges.as_deref()
    }
}

impl DefaultSkimItem {
    /// Get the display text (with ANSI codes if present) for rendering purposes
    #[inline]
    #[allow(dead_code)]
    #[must_use]
    pub fn get_display_text(&self) -> &str {
        &self.text
    }
}

impl From<String> for DefaultSkimItem {
    fn from(value: String) -> Self {
        Self {
            text: ItemText::Owned(value.into_boxed_str()),
            metadata: None,
        }
    }
}

impl SkimItem for DefaultSkimItem {
    #[inline]
    fn text(&self) -> Cow<'_, str> {
        // Return stripped text for matching when ANSI is enabled
        if let Some(stripped) = self.stripped_text() {
            Cow::Borrowed(stripped)
        } else {
            Cow::Borrowed(&self.text)
        }
    }

    fn output(&self) -> Cow<'_, str> {
        if let Some(orig) = self.orig_text() {
            Cow::Borrowed(orig)
        } else {
            Cow::Borrowed(&self.text)
        }
    }

    fn get_matching_ranges(&self) -> Option<&[(usize, usize)]> {
        // Return matching ranges if present in metadata
        self.matching_ranges()
    }

    fn hidden_ranges(&self) -> Option<&[(usize, usize)]> {
        self.hidden_ranges()
    }

    fn display(&self, mut context: DisplayContext) -> Line<'_> {
        if self.stripped_text().is_some() {
            // Parse the ANSI text using ansi-to-tui to get proper styled spans
            let Ok(parsed_text) = self.text.as_bytes().into_text() else {
                // Fallback to plain text if parsing fails
                return context.to_line(Cow::Borrowed(&self.text));
            };

            // Extract all spans from the parsed text, keeping the line breaks (`\n`, `\r\n` or `\r`)
            // between its lines, so that char positions match the stripped text (e.g. with
            // --read0). Like the parser, only a CR directly followed by LF in the raw text is CRLF.
            let mut stripped = visible_chars(&self.text);
            let mut all_spans: Vec<Span> = Vec::new();
            for (i, line) in parsed_text.lines.into_iter().enumerate() {
                if i > 0 {
                    let line_break = match stripped.next() {
                        Some(('\r', (byte, _))) if self.text.as_bytes().get(byte + 1) == Some(&b'\n') => {
                            stripped.next();
                            "\r\n"
                        }
                        Some(('\r', _)) => "\r",
                        _ => "\n",
                    };
                    all_spans.push(Span::raw(line_break));
                }
                for span in &line.spans {
                    stripped.by_ref().take(span.content.chars().count()).for_each(drop);
                }
                all_spans.extend(line.spans);
            }

            // When fields are hidden (--hide-nth), drop the hidden characters from the
            // parsed spans while preserving their ANSI styling, and remap the match
            // positions into the resulting visible coordinate space.
            let (all_spans, matches) = if let Some(hidden) = self.hidden_ranges() {
                let (_, map) = project_visible_text(self.text().as_ref(), hidden);
                let visible_spans = retain_visible_spans(all_spans, &map);
                let matches = project_matches(&context.matches.take().unwrap_or_default(), &map);
                (visible_spans, matches)
            } else if let Some(matches) = context.matches.take() {
                (all_spans, matches)
            } else {
                return Line::from(all_spans);
            };

            // Match positions are char indices in the stripped text, which is also the
            // text of the parsed spans. Keep the ANSI colors outside of the matches, and
            // their fg and modifiers inside (merged with the matched style).
            crate::highlight(
                all_spans,
                &matches,
                |ansi| merge_styles(context.base_style, ansi),
                |ansi, group| merge_styles(ansi, context.matched_style_for(group)),
            )
        } else if let Some(hidden) = self.hidden_ranges() {
            // Non-ANSI hidden path: remove the hidden characters and remap the match
            // highlight positions into the visible coordinate space.
            let (visible, map) = project_visible_text(&self.text, hidden);
            DisplayContext {
                matches: Some(project_matches(&context.matches.take().unwrap_or_default(), &map)),
                ..context
            }
            .to_line(Cow::Owned(visible))
        } else {
            // No ANSI mapping needed, use text as-is
            context.to_line(Cow::Borrowed(&self.text))
        }
    }

    fn disabled(&self) -> bool {
        self.metadata.as_ref().is_some_and(|x| x.disabled)
    }
}

/// Strip ANSI escape sequences from a string
///
/// This function removes all ANSI escape codes (CSI sequences, OSC sequences, etc.)
/// from the input string, leaving only the visible text.
///
/// Returns the stripped string as well as a mapping of positions. Each element in the
/// mapping vector is a tuple `(byte_position, char_position)` where:
/// - `byte_position`: The byte offset in the original raw string
/// - `char_position`: The character index in the original raw string
///
/// For the character at position `i` in the stripped string:
/// - `mapping[i].0` gives its byte position in the original string
/// - `mapping[i].1` gives its character index in the original string
///
/// Examples of ANSI codes that are stripped:
/// - `\x1b[31m` (set foreground color to red)
/// - `\x1b[01;32m` (bold green)
/// - `\x1b[0m` (reset)
/// - `\x1b]0;title\x07` (OSC sequences)
#[must_use]
pub fn strip_ansi(text: &str) -> (String, Vec<(usize, usize)>) {
    visible_chars(text).unzip()
}

/// Strip ANSI escapes without allocating a source position for each character.
pub(crate) fn strip_ansi_text(text: &str) -> String {
    if !DefaultSkimItem::contains_ansi_escape(text) {
        return text.to_owned();
    }
    let mut stripped = String::with_capacity(text.len());
    stripped.extend(visible_chars(text).map(|(ch, _)| ch));
    stripped
}

fn visible_chars(text: &str) -> impl Iterator<Item = (char, (usize, usize))> {
    let mut chars = text
        .char_indices()
        .enumerate()
        .map(|(index, (byte, ch))| (ch, (byte, index)))
        .peekable();
    std::iter::from_fn(move || {
        loop {
            let (ch, pos) = chars.next()?;
            if ch != '\x1b' {
                return Some((ch, pos));
            }
            let (escape, _) = chars.next()?;
            match escape {
                '[' => {
                    // CSI ends at the first ASCII letter.
                    chars.any(|(c, _)| c.is_ascii_alphabetic());
                }
                ']' => {
                    // OSC ends with BEL or ESC followed by a backslash.
                    while let Some((c, _)) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.next_if(|&(next, _)| next == '\\').is_some()) {
                            break;
                        }
                    }
                }
                '(' | ')' | '#' | '%' => {
                    chars.next();
                }
                _ => {}
            }
        }
    })
}

/// Replace the ANSI ESC code by a ?
///
/// Unsafe: bytes are parsed back from the original string or b'?'
/// No risk associated
fn escape_ansi(raw: &str) -> String {
    unsafe { String::from_utf8_unchecked(raw.bytes().map(|b| if b == 27 { b'?' } else { b }).collect()) }
}

/// Sort and merge a list of byte ranges into a canonical, non-overlapping form.
///
/// Empty ranges are dropped. Overlapping or touching ranges are merged so callers
/// can iterate the result assuming disjoint, ascending ranges.
#[must_use]
pub(crate) fn normalize_ranges(ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut sorted: Vec<(usize, usize)> = ranges.iter().copied().filter(|(s, e)| e > s).collect();
    sorted.sort_unstable();

    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(sorted.len());
    for (start, end) in sorted {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    merged
}

/// Remove the hidden byte ranges from `text`, returning the visible string and a
/// map from each original char index to its `Some(visible char index)`, or `None`
/// when that char falls inside a hidden range.
///
/// `hidden` must be normalized (see [`normalize_ranges`]): sorted, disjoint byte ranges.
#[must_use]
pub(crate) fn project_visible_text(text: &str, hidden: &[(usize, usize)]) -> (String, Vec<Option<usize>>) {
    let mut visible = String::with_capacity(text.len());
    let mut map = Vec::new();
    let mut vis_idx = 0usize;
    let mut hi = 0usize;

    for (byte_pos, ch) in text.char_indices() {
        while hi < hidden.len() && byte_pos >= hidden[hi].1 {
            hi += 1;
        }
        let is_hidden = hi < hidden.len() && byte_pos >= hidden[hi].0 && byte_pos < hidden[hi].1;
        if is_hidden {
            map.push(None);
        } else {
            map.push(Some(vis_idx));
            visible.push(ch);
            vis_idx += 1;
        }
    }

    (visible, map)
}

/// Drop hidden characters from already-parsed styled spans while preserving each
/// span's style, keeping the ANSI colors of the surviving characters intact.
///
/// `map` is the per-char index map produced by [`project_visible_text`]; the spans
/// are iterated in the same (stripped-text) char order the map is indexed by. Spans
/// that become empty after filtering are dropped.
#[must_use]
pub(crate) fn retain_visible_spans(spans: Vec<Span<'_>>, map: &[Option<usize>]) -> Vec<Span<'static>> {
    let mut out = Vec::with_capacity(spans.len());
    let mut char_idx = 0usize;
    for span in spans {
        let mut content = String::new();
        for ch in span.content.chars() {
            if map.get(char_idx).copied().flatten().is_some() {
                content.push(ch);
            }
            char_idx += 1;
        }
        if !content.is_empty() {
            out.push(Span::styled(content, span.style));
        }
    }
    out
}

/// Convert `matches` (in full-text char coordinates) into visible-text coordinates,
/// dropping the chars that fall inside hidden ranges.
///
/// `map` is the per-char index map produced by [`project_visible_text`].
#[must_use]
pub(crate) fn project_matches(matches: &MatchRange, map: &[Option<usize>]) -> MatchRange {
    matches.map_chars(|i| map.get(i).copied().flatten())
}

#[cfg(test)]
#[path = "item_tests.rs"]
mod test;
