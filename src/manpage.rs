//! Provides what's needed to generate skim's man page
use std::fmt::Write as _;
use std::io::Write;

use clap::CommandFactory;
use clap_mangen::Man;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use eyre::Result;
use roff::{Inline, Roff};

use crate::SkimOptions;
use crate::binds::{SkimEvent, get_default_key_map};
use crate::tui::actions::{ACTION_CATALOG, Action};

const THEME_SECTION: &str = "
Available themes:
    * none: base color scheme
    * molokai: molokai 256color
    * light: light 256color
    * 16: dark base16 theme
    * bw: black & white theme
    * dark | default: dark 256color, default value
    * all 4 catppuccin variants (with 3 per-term match colors: blue/red, green, mauve):
        * catppuccin-latte
        * catppuccin-macchiato
        * catppuccin-frappe
        * catppuccin-mocha

Available color names:
    * normal (or empty string): normal text
    * matched (or hl): matched text (accepts a list, see below)
    * current (or fg+): current line foreground
    * bg+: current line background (special case, always sets background)
    * current_match (or hl+): matched text in current line (accepts a list, see below)
    * query: query text
    * spinner: spinner character
    * info: info text (match count)
    * prompt: prompt text
    * cursor (or pointer): cursor/pointer
    * selected (or marker): selected item marker
    * header: header text
    * border: border lines
    * separator: horizontal separator (independent of borders and headers)
    * scrollbar: item list scrollbar thumb

Adding `-fg`, `_fg`, `-bg`, `_bg`, `-underline`, `_underline` sets the corresponding part of
the color. For instance, `normal-fg` (or simply `fg`) will set the foreground normal color.

Color formats:
    * 0-255: ANSI terminal color
    * #rrggbb: 24-bit color
    * a color name: black, red, green, yellow, blue, magenta, cyan, gray, darkgray,
      lightred, lightgreen, lightyellow, lightblue, lightmagenta, lightcyan, white

Per-term match colors:
    `matched` and `current_match` accept a `/`-separated list of colors, each with its
    own attrs. Each space-separated term of the query is highlighted with the next color
    of the list, cycling when there are more terms than colors. For instance
    `--color 'hl:magenta/green/blue,hl+:magenta:b/green:b/blue:b'`.
    A later `matched` / `current_match` foreground (`hl:...`, `hl-fg:...`) replaces the whole
    list, truncating it when it is shorter. With the other suffixes, a single color applies
    to every entry of the list (`hl-bg:236` sets the background of all of them). When
    `current_match` has fewer entries than `matched`, the missing ones take the first
    `current_match` entry with the foreground of the matching `matched` entry, and the
    other way around.

Available attrs:
    * x | regular: resets the modifiers, use it before the others
    * b | bold
    * u | underlined
    * c | crossed-out
    * d | dim
    * i | italic
    * r | reverse

Example: `--color '16,normal-fg:0+bold,matched-fg:#ffffff+u,cursor-bg:#deadbe'` will start with the
 base 16 theme and override it with a bold ANSI color 0 foreground (black), a hex ffffff (full
 white) underlined foreground for matched parts and a #deadbe (pale rose, apparently) cursor background.
";

const EXIT_CODES_SECTION: &str = "
* 0: success
* 1: no match
* 130: interrupt (ctrl-c or esc)
* others: error
";

const NORMAL_MODE_SS: &str = "
In normal mode, sk reads the input from stdin and displays the results interactively,
and the query is then used to fuzzily filter among the input lines.
";

const INTERACTIVE_MODE_SS: &str = "
Interactive mode is a special mode that allows you to run a command interactively and display
the results. It is enabled by the `--interactive` (or `-i`) option or by binding the
`toggle-interactive` action (default: <ctrl-q>).
The command is specified with the `--cmd` option.

Example: `sk --cmd 'rg {q} --color=always' --interactive` will use `rg` to search for the query
in the current directory and display the results interactively.
";

const KEYS_SS: &str = "
* ctrl-[a-z]
* ctrl-space
* ctrl-alt-[a-z]
* alt-[a-zA-Z]
* alt-[0-9]
* f[1-12]
* enter
* space
* bspace      (bs)
* alt-up
* alt-down
* alt-left
* alt-right
* alt-enter
* alt-space
* alt-bspace  (alt-bs)
* alt-/
* tab
* btab        (shift-tab)
* esc
* del
* up
* down
* left
* right
* home
* end
* pgup
* pgdn
* shift-up
* shift-down
* shift-left
* shift-right
* alt-shift-up
* alt-shift-down
* alt-shift-left
* alt-shift-right
* double-click
* any single character
";
const BINDABLE_EVENTS_SS: &str = concat!(
    "\n",
    "* change: the query changes\n",
    "* start: skim enters its event loop; fired once\n",
    "* load: the reader and matcher finish consuming the current input; ",
    "fired once per read, including reloads\n",
    "* result: filtering for the current query completes\n",
    "* focus: the focused item changes because of cursor movement or a result update\n",
    "* zero: the input stream is complete and the final search has no matches\n",
    "* one: the input stream is complete and the final search has exactly one match\n",
);

const ACTION_BINDINGS_SS: &str = concat!(
    "\n",
    "Actions can also be used as binding triggers. A follow-up chain bound to an action name runs immediately ",
    "after that action. Use the `act-` prefix for action triggers; it is recommended to avoid ambiguity and ",
    "required when the action name is also a key, for example `act-up:last`.\n\n",
    "Follow-up chains use non-recursive (`noremap`) semantics: their actions do not trigger further action ",
    "bindings. Add `suppress` to skip the triggering action's default behavior, for example ",
    "`act-up:suppress+down`.\n",
);

#[cfg(feature = "listen")]
const REMOTE_SECTION: &str = "
skim can be controlled from other processes, using the `--listen` (and optionally `--remote`) flags.

To achieve this, run the server instance using `sk --listen optional_address` (the address defaults to `sk`).
It will then start listening on a named socket for instructions. Only clients that run as the same user can send instructions.

To send instructions, you can use `sk --remote optional_address` or any other tool that allows us to interact with such sockets,
such as `socat` on linux: `echo 'ToggleIn' | socat -u STDIN ABSTRACT-CONNECT:optional_address`. Instructions correspond to skim's Actions and need to be sent in Ron format.
When using `sk --remote`, pipe in action chains (see the KEYBINDS section), for instance `echo 'up+select-row' | sk --remote optional_address`
";

/// Renders the list of bindable actions from the action catalog.
///
/// The list is generated from `define_action_catalog!` in `src/tui/actions.rs`,
/// so a new action shows up here (with its doc comment) automatically.
fn actions_ss() -> String {
    let mut res = String::from("\n");
    for action in ACTION_CATALOG.iter().filter(|action| action.is_bindable()) {
        let _ = writeln!(res, "* {}: {}", action.display_name(), action.summary());
    }
    res
}

/// Renders the runtime default keymap, keeping the manpage in sync with
/// [`get_default_key_map`].
fn default_keys_ss() -> String {
    let mut bindings = get_default_key_map()
        .iter()
        .map(|(key, actions)| {
            let actions = actions.iter().map(Action::name).collect::<Vec<_>>().join("+");
            (key_name(key), actions)
        })
        .collect::<Vec<_>>();
    bindings.sort_unstable_by(|left, right| left.0.cmp(&right.0));

    let mut res = String::from("\n");
    for (key, actions) in bindings {
        let _ = writeln!(res, "* {key}: {actions}");
    }
    res
}

fn key_name(key: &KeyEvent) -> String {
    if *key == SkimEvent::DoubleClick.key_event() {
        return "double-click".to_string();
    }

    // Crossterm can report back-tab with every modifier set. Keep the familiar
    // binding spelling instead of exposing that terminal representation.
    if key.code == KeyCode::BackTab && key.modifiers == KeyModifiers::all() {
        return "btab".to_string();
    }

    let mut parts = Vec::new();
    for (modifier, name) in [
        (KeyModifiers::CONTROL, "ctrl"),
        (KeyModifiers::ALT, "alt"),
        (KeyModifiers::SHIFT, "shift"),
        (KeyModifiers::SUPER, "super"),
        (KeyModifiers::HYPER, "hyper"),
        (KeyModifiers::META, "meta"),
    ] {
        if key.modifiers.contains(modifier) {
            parts.push(name.to_string());
        }
    }

    parts.push(match key.code {
        KeyCode::Backspace => "bspace".to_string(),
        KeyCode::Enter => "enter".to_string(),
        KeyCode::Left => "left".to_string(),
        KeyCode::Right => "right".to_string(),
        KeyCode::Up => "up".to_string(),
        KeyCode::Down => "down".to_string(),
        KeyCode::Home => "home".to_string(),
        KeyCode::End => "end".to_string(),
        KeyCode::PageUp => "pgup".to_string(),
        KeyCode::PageDown => "pgdn".to_string(),
        KeyCode::Tab => "tab".to_string(),
        KeyCode::BackTab => "btab".to_string(),
        KeyCode::Delete => "del".to_string(),
        KeyCode::Insert => "insert".to_string(),
        KeyCode::F(number) => format!("f{number}"),
        KeyCode::Char(' ') => "space".to_string(),
        KeyCode::Char(character) => character.to_string(),
        KeyCode::Null => "null".to_string(),
        KeyCode::Esc => "esc".to_string(),
        _ => format!("{:?}", key.code).to_lowercase(),
    });
    parts.join("-")
}

fn parse_str(src: &str) -> Vec<Inline> {
    let mut res = Vec::new();
    for line in src.lines() {
        res.push(Inline::Roman(line.to_string()));
        res.push(Inline::LineBreak);
    }
    res
}

fn section(c: &mut Roff, name: &str, content: &str) {
    c.control("SH", [name]);
    c.text(parse_str(content));
}

fn subsection(c: &mut Roff, name: &str, content: &str) {
    c.control("SS", [name]);
    c.text(parse_str(content));
}

/// Generate skim's manpage and write it to the writer
///
/// # Errors
///
/// Returns an error if writing to the output fails.
// The manpage generator writes many sections sequentially; splitting it would add
// indirection without meaningful simplification.
#[allow(clippy::too_many_lines)]
pub fn generate<W>(w: &mut W) -> Result<()>
where
    W: Write,
{
    let base = Man::new(SkimOptions::command());
    let mut custom = Roff::default();

    // Render normal sections, as would mangen do
    base.render_title(w)?;
    base.render_name_section(w)?;
    base.render_synopsis_section(w)?;

    // Render options
    base.render_options_section(w)?;

    // Add custom sections
    section(&mut custom, "MODES", "");
    subsection(&mut custom, "Normal mode", NORMAL_MODE_SS);
    subsection(&mut custom, "Interactive mode", INTERACTIVE_MODE_SS);
    section(
        &mut custom,
        "SEARCH",
        "
By default, skim will start in `extended search`, giving some characters will have meaning.
Example: `^test rs$ | sh$` will match items starting with test and ending with rs or sh.
",
    );
    subsection(
        &mut custom,
        "AND (space)",
        "A space between terms will act as an 'and' operator and will filter for items matching all terms.",
    );
    subsection(
        &mut custom,
        "OR (|)",
        "A vertical bar between terms will act as an 'or' operator and will filter for items matching one of the terms.",
    );
    subsection(
        &mut custom,
        "Exact match (')",
        "
If a term is prefixed by a `'`, sk will search for exact occurrences of that term.
Exact search can be enabled by default by the `--exact` command-line flag. In exact mode, `'` will disable exact matching for that term.
",
    );
    subsection(
        &mut custom,
        "Anchored match (^|$)",
        "If a term is prefixed by a `^` (resp. suffixed by a `$`), sk will search for matches starting (resp. ending) with that exact term.",
    );
    subsection(
        &mut custom,
        "Negation (!)",
        "If a term is prefixed by `!`, sk will exclude the items that match this term.",
    );

    section(
        &mut custom,
        "KEYBINDS",
        concat!(
            "\nBindings can be set by the `--bind` option, which takes a comma-separated list of ",
            "`<trigger>:<action>[+action2]` expressions. A trigger can be a key, a finder event, or an action ",
            "name.\n",
            "Actions can take arguments, specified either between parentheses `reload(ls)` or after a colon ",
            "`reload:ls`.\n",
        ),
    );
    subsection(&mut custom, "Available keys (aliases in parentheses)", KEYS_SS);
    subsection(&mut custom, "Bindable finder events", BINDABLE_EVENTS_SS);
    subsection(&mut custom, "Actions as binding triggers", ACTION_BINDINGS_SS);
    subsection(&mut custom, "Actions", &actions_ss());
    subsection(&mut custom, "Default key bindings", &default_keys_ss());

    section(
        &mut custom,
        "COMMAND EXPANSION",
        "
In the `preview` flag, `execute`, `reload`, `set-query`... binds, sk will expand placeholders:
* {} (or the string set with -I) will be expanded to the current item.
* {q} (or {cq} for legacy reasons) will be expanded to the current query input.
* {+} will be expanded to either the currently selected items in multi-select mode, or the current
 item in single-select.
* {n} will be expanded to the index of the current item.
* {+n} will be expanded to the index(es) of the corresponding {+} item(s).
* {FIELD_INDEX_EXPRESSION} will be expanded to the field index expression run against the current
 item.
* {+FIELD_INDEX_EXPRESSION} will be expanded to the field index expression run against the {+}
 item(s).
* {*}, {*n} and {*FIELD_INDEX_EXPRESSION} will be expanded in the same way for all the items that match
 the query. Long lists can exceed the maximum command length. Not available in `--output-format`.
* {q:FIELD_INDEX_EXPRESSION} will be expanded to the fields of the query, always separated by whitespace.
* {+:SEP}, {+n:SEP} and {+FIELD_INDEX_EXPRESSION:SEP} (also with `*`) will be expanded to a single argument, with the
 values joined by SEP. SEP cannot contain braces.

In commands, leading and trailing whitespace is removed from fields. Use the `s` flag to keep it, e.g. `{s1}`, `{+s2..}` or `{q:s1}`.

Placeholders are quoted. Use the `r` flag to disable this, e.g. `{r}`, `{r1}` or `{+r}`. The shell will then run
anything that the item contains: do not use it with items that you do not trust.

Put a backslash before a placeholder to keep it as is: `\\{1..10}` will be passed to the shell as `{1..10}`.
Braces that are not a placeholder are not changed.

Instead of placeholders, child commands can also read the same state from the `SKIM_*`/`FZF_*` variables listed under ENVIRONMENT VARIABLES.
",
    );
    subsection(
        &mut custom,
        "Field index expression",
        "
skim will expand some expressions between {..}.
It will expand to the corresponding fields, separated by the `--delimiter|-d` option (see there for details).
* `{n}` will be the n-th field.
* `{n..m}` will be the fields from n to m, inclusive, separated by a space
* `{n,m}` will be the n-th and m-th fields, in this order. Ranges can be used too.
* `{-n}` will be the n-th, starting from the end, -1 will be the last field etc.
",
    );

    section(&mut custom, "ENVIRONMENT VARIABLES", "");
    subsection(
        &mut custom,
        "SKIM_DEFAULT_COMMAND",
        "
If set, skim will collect items with this command if no input is piped in.
If not set, defaults to `find .` on unix-like systems and `dir /s /b /A:-D` on Windows.",
    );
    subsection(
        &mut custom,
        "SKIM_DEFAULT_OPTIONS",
        "Will be parsed and used as default options. Example: `--reverse --multi`",
    );
    subsection(
        &mut custom,
        "SKIM_OPTIONS_FILE",
        "
If the variable is set to the path of an existing file, the contents of this file will be parsed and used as default options.
It supports `#` as a comment start, which can be escaped using `##`.
Example:
```
# Preview
--preview 'echo {}'
--preview-window 'left:30%' # Preview window
--reverse
--prompt '## '
```
",
    );

    subsection(
        &mut custom,
        "NO_COLOR",
        "If set to a non-empty value, will disable coloring",
    );

    subsection(
        &mut custom,
        "Variables exported to child processes",
        "
Commands spawned by `--preview`, `execute`, `execute-silent` and `reload` inherit these variables.
Every value is exported twice: under a `SKIM_` prefix and under the same name with an `FZF_` prefix.
* `QUERY`: current query input.
* `CURRENT_ITEM`: text of the current item, with ANSI sequences stripped; unset when there is none.
* `SELECTED_ITEMS`: selected items, newline-separated.
* `POS`: 1-based position of the current item in the list.
* `TOTAL_COUNT`: total number of items.
* `MATCH_COUNT`: number of matched items.
* `SELECT_COUNT`: number of selected items.
* `LINES`, `COLUMNS`: height and width of the skim area.
* `DIRECTION`: list direction, `up` or `down`.
* `INPUT_STATE`: `enabled` or `disabled`.
* `PROMPT`, `POINTER`: current prompt and pointer (selector) strings.
* `ACTION`, `KEY`: name of the last action performed and last key pressed (empty before any input).
  `ACTION` is the action that is running, so a child spawned by a follow-up
  (`act-up:execute-silent(...)`) sees `execute-silent`.
* `WRAP`: `char` when item wrapping is enabled, otherwise unset.
* `PREVIEW_LINES`, `PREVIEW_COLUMNS`, `PREVIEW_TOP`, `PREVIEW_LEFT`: geometry of the preview
  window; only set when a preview is configured.
* `NTH`, `WITH_NTH`: current `--nth` and `--with-nth` values, when set.
A variable that does not apply to the current state is removed from the child's environment, so a
skim started inside another skim or fzf never passes the enclosing process's values through.
Example: `sk --preview 'printf %s \"$SKIM_QUERY\"'`.
",
    );

    section(&mut custom, "THEME", THEME_SECTION);

    #[cfg(feature = "listen")]
    section(&mut custom, "LISTEN/REMOTE", REMOTE_SECTION);

    section(&mut custom, "EXIT CODES", EXIT_CODES_SECTION);

    custom.to_writer(w)?;

    // Finish with mangen version section
    base.render_version_section(w)?;
    Ok(())
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;

    fn manpage_str() -> String {
        let mut buf = Vec::new();
        generate(&mut buf).expect("manpage generation should not fail");
        String::from_utf8(buf).expect("manpage output is valid UTF-8")
    }

    #[test]
    fn manpage_contains_version() {
        let out = manpage_str();
        let version = env!("CARGO_PKG_VERSION");
        assert!(
            out.contains(version),
            "manpage should contain package version {version}"
        );
    }

    #[test]
    fn help_and_manpage_document_every_visible_option() {
        let mut command = SkimOptions::command();
        let help = command.render_long_help().to_string();
        let man = manpage_str();
        for arg in command.get_arguments().filter(|arg| !arg.is_hide_set()) {
            if let Some(short) = arg.get_short() {
                assert!(help.contains(&format!("-{short}")), "help is missing -{short}");
                assert!(man.contains(&format!("\\-{short}")), "manpage is missing -{short}");
            }
            if let Some(long) = arg.get_long() {
                assert!(help.contains(&format!("--{long}")), "help is missing --{long}");
                let escaped = format!("\\-\\-{}", long.replace('-', "\\-"));
                assert!(man.contains(&escaped), "manpage is missing --{long}");
            }
        }
    }

    // The shipped manpage is generated from the default feature set (`just generate-files`).
    #[cfg(all(feature = "listen", not(feature = "image"), not(feature = "frizbee")))]
    #[test]
    fn shipped_manpage_matches_generator() {
        assert_eq!(manpage_str(), include_str!("../man/man1/sk.1").replace("\r\n", "\n"));
    }

    #[test]
    fn manpage_contains_key_options() {
        let out = manpage_str();
        for flag in ["query", "multi", "preview", "bind", "color"] {
            assert!(out.contains(flag), "manpage should mention '--{flag}'");
        }
    }

    #[test]
    fn manpage_contains_sections() {
        let out = manpage_str();
        for section in ["MODES", "SEARCH", "KEYBINDS", "EXIT CODES"] {
            assert!(out.contains(section), "manpage should contain section '{section}'");
        }
    }

    #[test]
    fn manpage_documents_child_env_vars() {
        let out = manpage_str();
        assert!(out.contains("Variables exported to child processes"));
        for var in [
            "SKIM_",
            "FZF_",
            "CURRENT_ITEM",
            "SELECTED_ITEMS",
            "DIRECTION",
            "INPUT_STATE",
            "ACTION",
            "KEY",
            "PREVIEW_LINES",
            "PREVIEW_TOP",
        ] {
            assert!(out.contains(var), "manpage should mention child env var '{var}'");
        }
    }

    #[test]
    fn manpage_documents_default_key_bindings() {
        let out = manpage_str();
        assert!(out.contains("Default key bindings"));
        for binding in [
            "* ctrl\\-a: beginning\\-of\\-line",
            "* enter: accept",
            "* tab: toggle+down",
            "* double\\-click: accept",
        ] {
            assert!(
                out.contains(binding),
                "manpage should contain default binding '{binding}'"
            );
        }
    }

    #[test]
    fn manpage_documents_every_bindable_action() {
        let out = manpage_str();
        for action in ACTION_CATALOG.iter().filter(|action| action.is_bindable()) {
            // roff escapes dashes in the rendered output
            let rendered = format!("* {}", action.display_name().replace('-', "\\-"));
            assert!(
                out.contains(&rendered),
                "manpage should document the '{}' action",
                action.name
            );
            assert!(
                !action.summary().is_empty(),
                "action '{}' needs a doc comment to document it",
                action.name
            );
        }
        // `custom` only exists for library users, it cannot be bound by name.
        assert!(!out.contains("* custom"), "the custom action should not be listed");
    }

    #[test]
    fn manpage_documents_bindable_events_and_actions() {
        let out = manpage_str();
        for event in ["change", "start", "load", "result", "focus", "zero", "one"] {
            assert!(out.contains(event), "manpage should document the '{event}' event");
        }
        assert!(out.contains("Actions as binding triggers"));
        assert!(out.contains("act\\-"));
        assert!(out.contains("noremap"));
        assert!(out.contains("suppress"));
    }
}
