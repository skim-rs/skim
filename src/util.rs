use crate::field::{FieldRange, get_string_by_field, parse_transform_fields};
use crate::helper::item::strip_ansi_text;
use crate::item::MatchedItem;
use crate::template::{self, Fields, Part, Source, Value};
use regex::Regex;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::prelude::v1::*;
use std::sync::LazyLock;

#[cfg(feature = "cli")]
/// Unescape a delimiter string to handle escape sequences like \x00, \t, \n, etc.
///
/// The result is a regex pattern: escapes that denote a literal regex
/// metacharacter (`\\`, `\x2e`, ...) stay escaped so they match literally.
///
/// Supported escape sequences:
/// - `\x00` - `\xff`: hexadecimal byte values
/// - `\t`: tab
/// - `\n`: newline
/// - `\r`: carriage return
/// - `\\`: backslash
///
/// # Examples
///
/// ```ignore
/// use skim::util::unescape_delimiter;
///
/// assert_eq!(unescape_delimiter(r"\x00"), "\0");
/// assert_eq!(unescape_delimiter(r"\t"), "\t");
/// assert_eq!(unescape_delimiter(r"\n"), "\n");
/// assert_eq!(unescape_delimiter(r"\\"), r"\\");
/// ```
pub fn unescape_delimiter(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars();

    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('x') => {
                    // Handle \xNN hex escape
                    let hex: String = chars.by_ref().take(2).collect();
                    if hex.len() == 2 {
                        if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                            // The result is a regex pattern, so a byte that is
                            // a regex metacharacter (e.g. \x2e for a literal
                            // dot) must stay escaped to match literally.
                            // Other bytes are pushed as chars; regex works
                            // with strings, so this also covers \x00.
                            if b"\\.+*?()|[]{}^$#&-~".contains(&byte) {
                                result.push('\\');
                            }
                            result.push(byte as char);
                        } else {
                            // Invalid hex, keep as literal
                            result.push('\\');
                            result.push('x');
                            result.push_str(&hex);
                        }
                    } else {
                        // Not enough hex digits
                        result.push('\\');
                        result.push('x');
                        result.push_str(&hex);
                    }
                }
                Some('t') => result.push('\t'),
                Some('n') => result.push('\n'),
                Some('r') => result.push('\r'),
                // Keep the regex escape: the pattern for a literal
                // backslash delimiter is `\\`, and a single trailing
                // backslash would not compile as a regex at all.
                Some('\\') => result.push_str(r"\\"),
                None => result.push('\\'),
                Some(other) => {
                    // Unknown escape, keep both backslash and character
                    result.push('\\');
                    result.push(other);
                }
            }
        } else {
            result.push(c);
        }
    }

    result
}

pub fn read_file_lines(filename: &str) -> std::result::Result<Vec<String>, std::io::Error> {
    let file = File::open(filename)?;
    BufReader::new(file).lines().collect()
}

// Escape for the child process's argv parser, then for CMD's metacharacter parser.
// Shell-bound expansion must reject CR/LF separately; CMD cannot safely quote them.
// This quotes a CMD /c argument, not batch-file source, where literal `%` must be doubled.
#[cfg(any(windows, test))]
fn quote_cmd_arg(s: &str) -> String {
    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for c in s.chars() {
        if c == '"' {
            quoted.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        quoted.push(c);
        slashes = if c == '\\' { slashes + 1 } else { 0 };
    }
    quoted.extend(std::iter::repeat_n('\\', slashes));
    quoted.push('"');

    let mut escaped = String::new();
    for c in quoted.chars() {
        if "&|<>()^%!\"".contains(c) {
            escaped.push('^');
        }
        escaped.push(c);
    }
    escaped
}

pub(crate) fn quote_shell_arg(s: &str) -> String {
    #[cfg(windows)]
    {
        quote_cmd_arg(s)
    }
    #[cfg(not(windows))]
    {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// Replace the fields in `pattern` with the items, expanding {...} patterns
///
/// Replaces:
/// - `{}` (or `replstr`) -> current item
/// - `{1..}`, `{1,3}` etc -> fields of the current item
/// - `{n}` -> index of the current item
/// - `{+}`, `{+1..}`, `{+n}` -> same, for all selected items, or the current one if there are none
/// - `{+:SEP}`, `{+1..:SEP}`, `{+n:SEP}` -> same, joined with `SEP` into a single argument
/// - `{*}`, `{*1..}`, `{*n}`, `{*:SEP}` etc -> same, for all matched items. They are only known in
///   the commands that skim runs: here, this expands to nothing
/// - `{r}`, `{r1..}`, `{+r}` etc -> same, without quotes
/// - `{q}` -> current query
/// - `{q:1..}` -> fields of the current query, separated by whitespace
/// - `{cq}` -> current command query
///
/// `\{}` expands to a literal `{}`, and so on for every placeholder. Other text is unchanged.
///
/// With `quote_args`, replacements are arguments for `sh` on Unix or CMD on Windows, and fields
/// are trimmed unless they have the `s` flag (`{s1..}`).
/// Placeholders must not be enclosed in additional quotes. Commands that invoke
/// another shell must also account for that shell's parsing rules.
/// On Windows, writing the result as batch-file source requires doubling literal
/// `%` characters. This extra step is not used for direct CMD invocation or `%*`
/// forwarding; `CALL` adds another expansion pass and needs separate handling.
#[allow(clippy::too_many_arguments)]
pub fn printf<'a>(
    pattern: &str,
    delimiter: &Regex,
    replstr: &str,
    selected: &(impl Iterator<Item = &'a MatchedItem> + std::clone::Clone),
    current: &Option<MatchedItem>,
    query: &str,
    command_query: &str,
    quote_args: bool,
) -> String {
    expand_template(
        pattern,
        delimiter,
        replstr,
        selected,
        current.as_ref(),
        Vec::new,
        query,
        command_query,
        quote_args,
    )
}

/// `printf` with the matched items, which are only listed if `pattern` uses them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_template<'a>(
    pattern: &str,
    delimiter: &Regex,
    replstr: &str,
    selected: &(impl Iterator<Item = &'a MatchedItem> + std::clone::Clone),
    current: Option<&MatchedItem>,
    matched: impl Fn() -> Vec<MatchedItem>,
    query: &str,
    command_query: &str,
    quote_args: bool,
) -> String {
    let quote = |s: &str, raw: bool| {
        let s = s.replace('\0', "\\0");
        if quote_args && !raw { quote_shell_arg(&s) } else { s }
    };
    // Like fzf, trim command arguments but not the program's own output
    let trim = |field: String, fields: &Fields| {
        if quote_args && !fields.keep_space {
            field.trim().to_string()
        } else {
            field
        }
    };
    let expand = |item: &MatchedItem, value: &Value| match value {
        Value::Text => strip_ansi_text(&item.output()),
        Value::Index => item.index.to_string(),
        Value::Field(fields) => {
            let field = item_fields(&strip_ansi_text(&item.output()), delimiter, &fields.ranges);
            trim(field, fields)
        }
    };

    let mut res = String::new();
    for part in template::parse(pattern, replstr) {
        match part {
            Part::Literal(s) => res.push_str(s),
            Part::Query => res.push_str(&quote(query, false)),
            Part::QueryField(fields) => {
                let field = trim(query_fields(query, &fields.ranges), &fields);
                res.push_str(&quote(&field, false));
            }
            Part::CommandQuery => res.push_str(&quote(command_query, false)),
            Part::Items {
                source,
                value,
                raw,
                separator,
            } => {
                let matched_items;
                let mut items: Vec<_> = match source {
                    Source::Current => Vec::new(),
                    Source::Selected => selected.clone().collect(),
                    Source::Matched => {
                        matched_items = matched();
                        matched_items.iter().collect()
                    }
                };
                if items.is_empty() && source != Source::Matched {
                    items.extend(current);
                }
                let values: Vec<_> = items.into_iter().map(|item| expand(item, &value)).collect();
                if let Some(separator) = separator {
                    res.push_str(&quote(&values.join(separator), raw));
                } else if values.is_empty() && source != Source::Matched {
                    res.push_str(&quote("", raw));
                } else {
                    let raw = raw || value == Value::Index;
                    let args: Vec<_> = values.iter().map(|value| quote(value, raw)).collect();
                    res.push_str(&args.join(" "));
                }
            }
        }
    }
    res
}

/// Joins the fields with the delimiters that follow them, except the last one.
fn item_fields(text: &str, delimiter: &Regex, ranges: &[FieldRange]) -> String {
    let field = |range| get_string_by_field(delimiter, text, range);
    let Some(last) = ranges.iter().rposition(|range| field(range).is_some()) else {
        return String::new();
    };
    parse_transform_fields(delimiter, text, &ranges[..last]) + field(&ranges[last]).unwrap_or_default()
}

/// Joins the words of the query, with the whitespace that follows them.
fn query_fields(query: &str, ranges: &[FieldRange]) -> String {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\t\n ]+[\t\n ]*").unwrap());
    let words: Vec<_> = WORD.find_iter(query).map(|word| word.as_str()).collect();
    ranges
        .iter()
        .filter_map(|range| range.to_index_pair(words.len()))
        .flat_map(|(start, end)| &words[start..end])
        .copied()
        .collect()
}

#[cfg(test)]
#[path = "util_tests.rs"]
mod test;
