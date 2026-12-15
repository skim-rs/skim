use std::time::Instant;

/// Default inline info separator
pub const DEFAULT_SEPARATOR: &str = "  < ";
pub(crate) const SPINNER_DURATION: u32 = 200;
/// Default `--spinner` frames
pub const DEFAULT_SPINNER: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";

/// The current frame of the `frames` spinner, `None` when the spinner is disabled.
// shortcut: one frame per char, so a multi-codepoint grapheme is split; use graphemes if users ask.
pub(crate) fn spinner_char(start: Instant, frames: &str) -> Option<char> {
    let count = frames.chars().count();
    if count == 0 {
        return None;
    }
    let index = (start.elapsed().as_millis() / u128::from(SPINNER_DURATION)) as usize % count;
    frames.chars().nth(index)
}

/// Simplified display mode for the info/status line
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub enum InfoDisplay {
    /// Display info in a separate line (default)
    #[default]
    Default,
    /// Display all info in a separate line, left-aligned
    Left,
    /// Display all info in a separate line, right-aligned
    Right,
    /// Display info inline with the input
    Inline,
    /// Hide the info display
    Hidden,
    /// Inline and right-aligned
    InlineRight,
}
impl InfoDisplay {
    pub(crate) fn is_inline(&self) -> bool {
        matches!(self, InfoDisplay::Inline | InfoDisplay::InlineRight)
    }
}

/// Full display mode for the info/status line
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct Info {
    /// The `InfoDisplay`
    pub display: InfoDisplay,
    /// The separator, specified if the display is inline
    pub separator: Option<String>,
}

impl Info {
    pub(crate) fn separator(&self) -> Option<&str> {
        self.separator.as_deref()
    }
}

impl From<InfoDisplay> for Info {
    fn from(value: InfoDisplay) -> Self {
        let is_inline = value.is_inline();
        Self {
            display: value,
            separator: if is_inline {
                Some(String::from(DEFAULT_SEPARATOR))
            } else {
                None
            },
        }
    }
}

impl From<&str> for Info {
    fn from(s: &str) -> Self {
        use InfoDisplay::{Default, Hidden, Inline, InlineRight, Left, Right};
        let mut parts = s.split(':');

        let display = match parts.next() {
            None | Some("default") => Default,
            Some("left") => Left,
            Some("right") => Right,
            Some("inline") => Inline,
            Some("inline-right") => InlineRight,
            Some("hidden") => Hidden,
            Some(x) => panic!(
                "Failed to parse {x} as an InfoDisplay. Possible options are `default`, `left`, `right`, `inline`, `inline-right` or `hidden`"
            ),
        };
        let separator = if display.is_inline() {
            parts.next().or(Some(DEFAULT_SEPARATOR)).map(String::from)
        } else {
            None
        };
        Self { display, separator }
    }
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;

    #[test]
    fn spinner_char_returns_first_frame_immediately() {
        // No elapsed time → index 0.
        assert_eq!(spinner_char(Instant::now(), DEFAULT_SPINNER), Some('⠋'));
        assert_eq!(spinner_char(Instant::now(), "🌑🌒"), Some('🌑'));
        assert_eq!(spinner_char(Instant::now(), ""), None);
    }

    #[test]
    fn spinner_char_cycles_through_frames() {
        let start = Instant::now()
            .checked_sub(std::time::Duration::from_millis(u64::from(SPINNER_DURATION) * 7 / 2))
            .unwrap();
        assert_eq!(spinner_char(start, "ab"), Some('b'));
    }

    #[test]
    fn info_display_is_inline() {
        assert!(InfoDisplay::Inline.is_inline());
        assert!(InfoDisplay::InlineRight.is_inline());
        assert!(!InfoDisplay::Default.is_inline());
        assert!(!InfoDisplay::Left.is_inline());
        assert!(!InfoDisplay::Right.is_inline());
        assert!(!InfoDisplay::Hidden.is_inline());
    }

    #[test]
    fn info_from_display_sets_separator_only_when_inline() {
        let inline = Info::from(InfoDisplay::Inline);
        assert_eq!(inline.separator(), Some(DEFAULT_SEPARATOR));

        let right = Info::from(InfoDisplay::InlineRight);
        assert_eq!(right.separator(), Some(DEFAULT_SEPARATOR));

        let default = Info::from(InfoDisplay::Default);
        assert_eq!(default.separator(), None);

        let left = Info::from(InfoDisplay::Left);
        assert_eq!(left.separator(), None);

        let right = Info::from(InfoDisplay::Right);
        assert_eq!(right.separator(), None);

        let hidden = Info::from(InfoDisplay::Hidden);
        assert_eq!(hidden.separator(), None);
    }

    #[test]
    fn info_from_str_parses_each_mode() {
        assert_eq!(Info::from("default").display, InfoDisplay::Default);
        assert_eq!(Info::from("left").display, InfoDisplay::Left);
        assert_eq!(Info::from("right").display, InfoDisplay::Right);
        assert_eq!(Info::from("inline").display, InfoDisplay::Inline);
        assert_eq!(Info::from("inline-right").display, InfoDisplay::InlineRight);
        assert_eq!(Info::from("hidden").display, InfoDisplay::Hidden);
    }

    #[test]
    fn info_from_str_uses_custom_and_default_separator() {
        // Inline with an explicit separator after the colon.
        assert_eq!(Info::from("inline: | ").separator(), Some(" | "));
        // Inline without a separator falls back to the default.
        assert_eq!(Info::from("inline").separator(), Some(DEFAULT_SEPARATOR));
        // Non-inline modes never carry a separator.
        assert_eq!(Info::from("hidden").separator(), None);
    }

    #[test]
    #[should_panic(expected = "Failed to parse")]
    fn info_from_str_panics_on_unknown_mode() {
        let _ = Info::from("bogus");
    }
}
