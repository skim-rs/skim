//! Parser for the placeholders in command and output templates (`{}`, `{+1..}`, `{q}`...).
//!
//! Edge cases follow fzf: whatever is not a valid placeholder is literal text, and a backslash
//! before a valid placeholder keeps that placeholder verbatim.

use crate::field::FieldRange;

#[derive(Debug, PartialEq)]
pub(crate) enum Part<'a> {
    Literal(&'a str),
    Query,
    QueryField(Fields),
    CommandQuery,
    Items {
        source: Source,
        value: Value,
        /// Do not quote
        raw: bool,
        /// With a separator, the joined values are a single argument
        separator: Option<&'a str>,
    },
}

#[derive(Debug, PartialEq)]
pub(crate) enum Source {
    Current,
    /// The selected items, or the current one if nothing is selected
    Selected,
    /// All the items that match the query
    Matched,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Value {
    Text,
    Index,
    Field(Fields),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Fields {
    pub(crate) ranges: Vec<FieldRange>,
    pub(crate) keep_space: bool,
}

pub(crate) fn parse<'a>(template: &'a str, replstr: &str) -> Vec<Part<'a>> {
    let mut parts = Vec::new();
    let mut literal_start = 0;
    let mut pos = 0;
    while let Some(c) = template[pos..].chars().next() {
        let rest = &template[pos..];
        if let Some((part, len)) = parse_placeholder(rest, replstr) {
            parts.push(Part::Literal(&template[literal_start..pos]));
            parts.push(part);
            pos += len;
            literal_start = pos;
        } else if let Some((_, len)) = rest.strip_prefix('\\').and_then(|s| parse_placeholder(s, replstr)) {
            parts.push(Part::Literal(&template[literal_start..pos]));
            literal_start = pos + 1;
            pos = literal_start + len;
        } else {
            pos += c.len_utf8();
        }
    }
    parts.push(Part::Literal(&template[literal_start..]));
    parts
}

/// Whether the expansion depends on the list of matched items.
pub(crate) fn uses_matched(template: &str, replstr: &str) -> bool {
    parse(template, replstr).iter().any(|part| {
        matches!(
            part,
            Part::Items {
                source: Source::Matched,
                ..
            }
        )
    })
}

/// Parses the placeholder at the start of `s`, and returns it with its length in bytes.
pub(crate) fn parse_placeholder<'a>(s: &'a str, replstr: &str) -> Option<(Part<'a>, usize)> {
    if !replstr.is_empty() && s.starts_with(replstr) {
        let part = Part::Items {
            source: Source::Current,
            value: Value::Text,
            raw: false,
            separator: None,
        };
        return Some((part, replstr.len()));
    }
    let body = s.strip_prefix('{')?;
    let (body, _) = body.split_at(body.find(['{', '}'])?);
    // `body` stopped at the first brace: an opening one means that this one is literal
    if !s[1 + body.len()..].starts_with('}') {
        return None;
    }
    Some((parse_body(body)?, body.len() + 2))
}

fn parse_body(body: &str) -> Option<Part<'_>> {
    match body {
        "q" => return Some(Part::Query),
        "cq" => return Some(Part::CommandQuery),
        _ => {}
    }
    if let Some(fields) = body.strip_prefix("q:") {
        let (ranges, keep_space) = fields.strip_prefix('s').map_or((fields, false), |f| (f, true));
        return parse_ranges(ranges).map(|ranges| Part::QueryField(Fields { ranges, keep_space }));
    }
    let (expr, separator) = match body.split_once(':') {
        Some((expr, separator)) => (expr, Some(separator)),
        None => (body, None),
    };
    let target = expr.trim_start_matches(['+', '*', 's', 'r']);
    let flags = &expr[..expr.len() - target.len()];
    let keep_space = flags.contains('s');
    let raw = flags.contains('r');
    let value = match target {
        "" if !flags.is_empty() => Value::Text,
        "n" if !keep_space && !raw => Value::Index,
        _ => Value::Field(Fields {
            ranges: parse_ranges(target)?,
            keep_space,
        }),
    };
    let source = if flags.contains('*') {
        Source::Matched
    } else if flags.contains('+') {
        Source::Selected
    } else if separator.is_none() {
        Source::Current
    } else {
        return None;
    };
    Some(Part::Items {
        source,
        value,
        raw,
        separator,
    })
}

fn parse_ranges(s: &str) -> Option<Vec<FieldRange>> {
    s.split(',').map(parse_range).collect()
}

/// `FieldRange::from_str` is lenient for `--nth`. Here, a range that fzf rejects (`{0..5}`,
/// `{1-2}`, `{-1..2}`) must stay in the command.
fn parse_range(s: &str) -> Option<FieldRange> {
    let range = FieldRange::from_str(s)?;
    let valid = match range {
        FieldRange::Single(i) | FieldRange::LeftInf(i) => i != 0,
        FieldRange::RightInf(i) => i != 0 || s == "..",
        FieldRange::Both(left, right) => s.contains("..") && left != 0 && right != 0 && !(left < 0 && right > 0),
    };
    valid.then_some(range)
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod test;
