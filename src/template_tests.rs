use super::*;

fn field(range: FieldRange) -> Value {
    Value::Field(Fields {
        ranges: vec![range],
        keep_space: false,
    })
}

/// Parses a template that is a single placeholder.
fn placeholder(template: &str) -> Part<'_> {
    let mut parts = parse(template, "{}");
    assert_eq!(parts.len(), 3, "not a single placeholder: {template}");
    assert_eq!((&parts[0], &parts[2]), (&Part::Literal(""), &Part::Literal("")));
    parts.swap_remove(1)
}

/// Expands every placeholder to `@`.
fn shape(template: &str, replstr: &str) -> String {
    parse(template, replstr)
        .into_iter()
        .map(|part| if let Part::Literal(s) = part { s } else { "@" })
        .collect()
}

#[test]
fn placeholders() {
    use FieldRange::{Both, LeftInf, RightInf, Single};
    let items = |source, value, separator| Part::Items {
        source,
        value,
        raw: false,
        separator,
    };
    let current = |value| items(Source::Current, value, None);
    let selected = |value, separator| items(Source::Selected, value, separator);
    let matched = |value, separator| items(Source::Matched, value, separator);
    for (template, expected) in [
        ("{}", current(Value::Text)),
        ("{s}", current(Value::Text)),
        ("{q}", Part::Query),
        ("{cq}", Part::CommandQuery),
        ("{n}", current(Value::Index)),
        ("{1}", current(field(Single(1)))),
        ("{..}", current(field(RightInf(0)))),
        ("{..-2}", current(field(LeftInf(-2)))),
        ("{+}", selected(Value::Text, None)),
        ("{+n}", selected(Value::Index, None)),
        ("{+-1}", selected(field(Single(-1)), None)),
        ("{+:}", selected(Value::Text, Some(""))),
        ("{+::}", selected(Value::Text, Some(":"))),
        ("{+n:a:b}", selected(Value::Index, Some("a:b"))),
        ("{+1..3:, }", selected(field(Both(1, 3)), Some(", "))),
        ("{*}", matched(Value::Text, None)),
        ("{*n:,}", matched(Value::Index, Some(","))),
        ("{+*1}", matched(field(Single(1)), None)),
    ] {
        assert_eq!(placeholder(template), expected, "{template}");
    }
    let spaced = || {
        Value::Field(Fields {
            ranges: vec![Single(1)],
            keep_space: true,
        })
    };
    assert_eq!(placeholder("{s1}"), current(spaced()));
    assert_eq!(placeholder("{+s1}"), selected(spaced(), None));
    assert_eq!(placeholder("{s+1}"), selected(spaced(), None));
    assert_eq!(
        placeholder("{+r1}"),
        Part::Items {
            source: Source::Selected,
            value: field(Single(1)),
            raw: true,
            separator: None,
        }
    );
    assert_eq!(
        placeholder("{q:s2..,1}"),
        Part::QueryField(Fields {
            ranges: vec![RightInf(2), Single(1)],
            keep_space: true,
        })
    );
}

#[test]
fn other_text_is_literal() {
    for template in [
        "",
        "{",
        "}",
        "\\",
        "tail {abc",
        "awk '{print $1}'",
        "é{é}é",
        "{ q }",
        "{zz}",
        "{+zz}",
        "{+q}",
        "{sn}",
        "{rn}",
        "{1,}",
        "{,1}",
        "{1,0}",
        "{a,b}",
        "{q:}",
        "{q:x}",
        "{cq:1}",
        "{:,}",
        "{1:,}",
        "{0}",
        "{0..5}",
        "{1..0}",
        "{-1..2}",
        "{1-2}",
        "\\{zz}",
        "\\n",
    ] {
        assert_eq!(parse(template, "{}"), [Part::Literal(template)][..], "{template}");
    }
}

#[test]
fn nesting_and_escapes() {
    for (template, replstr, expected) in [
        ("awk '{ if (x) { print } }' {1}", "{}", "awk '{ if (x) { print } }' @"),
        ("f() { echo {1}; }; f", "{}", "f() { echo @; }; f"),
        ("{{}} {{{2}}} {", "{}", "{@} {{@}} {"),
        ("{+:{}}", "{}", "{+:@}"),
        // Escapes
        ("\\{} \\{1,2} \\{+:,}", "{}", "{} {1,2} {+:,}"),
        ("\\\\{}", "{}", "\\{}"),
        // Custom replstr
        ("{} ## \\##", "##", "{} @ ##"),
        ("{+:%} %", "%", "@ @"),
        ("a\\x", "\\x", "a@"),
        ("ab {} {1}", "", "ab {} @"),
    ] {
        assert_eq!(shape(template, replstr), expected, "{template}");
    }
}
