use super::*;
use crate::item::MatchedItem;
use regex::Regex;
use std::sync::Arc;

fn make_item(s: &'static str) -> MatchedItem {
    MatchedItem::new(Arc::new(s), 0, 0)
}

#[test]
fn test_quote_cmd_arg() {
    for (input, expected) in [
        ("", r#"^"^""#),
        ("hello world", r#"^"hello world^""#),
        ("%PATH%", r#"^"^%PATH^%^""#),
        (r#"a"b"#, r#"^"a\^"b^""#),
        (r#"a\"b"#, r#"^"a\\\^"b^""#),
        (r"C:\some path\", r#"^"C:\some path\\^""#),
        ("&|<>()^%!", r#"^"^&^|^<^>^(^)^^^%^!^""#),
        ("café 日本語", r#"^"café 日本語^""#),
    ] {
        assert_eq!(quote_cmd_arg(input), expected, "input: {input:?}");
    }
}

#[test]
fn test_printf_joined_values_are_quoted_once() {
    let delimiter = Regex::new(" ").unwrap();
    for (pattern, items, expected) in [
        ("{+:,}", vec![make_item("a b"), make_item("c'd")], "a b,c'd"),
        ("{+1:,}", vec![make_item("a'b x"), make_item("c y")], "a'b,c"),
        ("{+:,}", vec![], "a b"),
    ] {
        assert_eq!(
            printf(
                pattern,
                &delimiter,
                "{}",
                &items.iter(),
                &Some(make_item("a b")),
                "",
                "",
                true,
            ),
            quote_shell_arg(expected),
        );
    }
}

// Run the test binary through CMD to check both CMD parsing and Windows argv parsing.
#[cfg(windows)]
#[test]
fn test_cmd_argv_round_trip() {
    const CHILD_ENV: &str = "SKIM_TEST_CMD_ARG";
    const EXE_ENV: &str = "SKIM_TEST_CMD_EXE";
    if let Ok(expected) = std::env::var(CHILD_ENV) {
        assert_eq!(std::env::args().next_back().unwrap(), expected);
        return;
    }

    let delimiter = Regex::new(" ").unwrap();
    let executable = std::env::current_exe().unwrap();
    let quoted_executable = quote_cmd_arg(executable.to_str().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let forwarding_wrapper = dir.path().join("forward arguments.cmd");
    let literal_wrapper = dir.path().join("wrapper.cmd");
    // Use the Unicode environment for the executable path, not the batch file's code page.
    std::fs::write(&forwarding_wrapper, format!("@\"%{EXE_ENV}%\" %*\r\n")).unwrap();

    for value in [
        "hello world",
        "a\"b",
        "a\\\"b",
        "C:\\some path\\",
        "&|<>()^%!",
        "%PATH%",
        "café 日本語",
    ] {
        let arguments = format!(
            "--exact util::test::test_cmd_argv_round_trip --skip {}",
            printf("{q}", &delimiter, "{}", &[].iter(), &None, value, "", true,),
        );
        let mut commands = vec![
            ("direct CMD", format!("{quoted_executable} {arguments}")),
            (
                "batch forwarding",
                // Batch paths use CMD quotes, not external-program argv escaping.
                format!("@\"{}\" {arguments}", forwarding_wrapper.display()),
            ),
        ];
        if value == "%PATH%" {
            // Escape literal percent signs in batch source, but keep environment references expandable.
            std::fs::write(
                &literal_wrapper,
                format!("@\"%{EXE_ENV}%\" {}\r\n", arguments.replace('%', "%%")),
            )
            .unwrap();
            commands.push(("batch literal", format!("@\"{}\"", literal_wrapper.display())));
        }
        for (context, command) in commands {
            let output = crate::shell_cmd(&command)
                .env(CHILD_ENV, value)
                .env(EXE_ENV, &executable)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "context: {context}, value: {value:?}, output: {output:?}"
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        }
    }
}

#[test]
fn test_unescape_delimiter() {
    assert_eq!(unescape_delimiter(r"\x00"), "\0");
    assert_eq!(unescape_delimiter(r"\t"), "\t");
    assert_eq!(unescape_delimiter(r"\n"), "\n");
    assert_eq!(unescape_delimiter(r"\r"), "\r");
    assert_eq!(unescape_delimiter(r"\\"), r"\\");
    // Hex escapes for regex metacharacters stay literal in the pattern
    assert_eq!(unescape_delimiter(r"\x2e"), r"\.");
    assert_eq!(unescape_delimiter(r"\x5c"), r"\\");
    assert_eq!(unescape_delimiter(r"\x7c"), r"\|");
    assert_eq!(unescape_delimiter(r"\x09"), "\t");
    assert_eq!(unescape_delimiter(r"\x0a"), "\n");
    assert_eq!(unescape_delimiter(r"foo\x00bar"), "foo\0bar");
    assert_eq!(unescape_delimiter(r"[\t\n ]+"), "[\t\n ]+");
    // Invalid escape sequences should be kept as-is
    assert_eq!(unescape_delimiter(r"\xGG"), r"\xGG");
    assert_eq!(unescape_delimiter(r"\x0"), r"\x0");
}

#[test]
fn test_regex_null_byte_matching() {
    use regex::Regex;

    // Test that Regex can match null bytes
    let delimiter = unescape_delimiter(r"\x00");
    let re = Regex::new(&delimiter).unwrap();
    let text = "a\x00b\x00c";

    let matches: Vec<_> = re.find_iter(text).collect();
    assert_eq!(matches.len(), 2, "Should find 2 null byte delimiters");
    assert_eq!(matches[0].start(), 1);
    assert_eq!(matches[0].end(), 2);
    assert_eq!(matches[1].start(), 3);
    assert_eq!(matches[1].end(), 4);
}

#[test]
fn test_regex_escaped_delimiter_matching() {
    use regex::Regex;

    // A backslash delimiter (e.g. for Windows paths) must compile and
    // match a literal backslash.
    let re = Regex::new(&unescape_delimiter(r"\\")).unwrap();
    assert_eq!(re.find_iter(r"a\b\c").count(), 2);

    // \x2e is a literal dot, not the any-character metacharacter.
    let re = Regex::new(&unescape_delimiter(r"\x2e")).unwrap();
    assert!(re.is_match("a.b"));
    assert!(!re.is_match("axb"));
}

#[test]
fn test_printf() {
    let pattern = "[1] {} [2] {..2} [3] {2..} [4] {+} [5] {q} [6] {cq} [7] {+:, } [8] {+n:','}";
    let items = [
        make_item("item 1"),
        make_item("item 2"),
        make_item("item 3"),
        make_item("item 4"),
    ];
    let delimiter = Regex::new(" ").unwrap();
    assert_eq!(
        &printf(
            pattern,
            &delimiter,
            "{}",
            &items.iter(),
            &Some(make_item("item 2")),
            "query",
            "cmd query",
            true
        ),
        if cfg!(unix) {
            "[1] 'item 2' [2] 'item 2' [3] '2' [4] 'item 1' 'item 2' 'item 3' 'item 4' [5] 'query' [6] 'cmd query' [7] 'item 1, item 2, item 3, item 4' [8] '0'\\'','\\''0'\\'','\\''0'\\'','\\''0'"
        } else {
            r#"[1] ^"item 2^" [2] ^"item 2^" [3] ^"2^" [4] ^"item 1^" ^"item 2^" ^"item 3^" ^"item 4^" [5] ^"query^" [6] ^"cmd query^" [7] ^"item 1, item 2, item 3, item 4^" [8] ^"0','0','0','0^""#
        }
    );
}
#[test]
fn test_printf_plus() {
    assert_eq!(
        printf(
            "{+}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[make_item("1"), make_item("2")].iter(),
            &Some(make_item("1")),
            "q",
            "cq",
            true
        ),
        if cfg!(unix) { "'1' '2'" } else { r#"^"1^" ^"2^""# }
    );
    assert_eq!(
        printf(
            "{+}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[].iter(),
            &Some(make_item("1")),
            "q",
            "cq",
            true
        ),
        if cfg!(unix) { "'1'" } else { r#"^"1^""# }
    );
}
#[test]
fn test_printf_norec() {
    assert_eq!(
        printf(
            "{}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[].iter(),
            &Some(make_item("{..2}")),
            "q",
            "cq",
            true
        ),
        if cfg!(unix) { "'{..2}'" } else { r#"^"{..2}^""# }
    );
}
#[test]
fn test_printf_replstr() {
    assert_eq!(
        printf(
            "{} ##",
            &Regex::new(" ").unwrap(),
            "##",
            &[make_item("1"), make_item("2")].iter(),
            &Some(make_item("1")),
            "q",
            "cq",
            true
        ),
        if cfg!(unix) { "{} '1'" } else { r#"{} ^"1^""# }
    );
}

/// `{n}` expands to the current item's input index.
#[test]
fn test_printf_index() {
    assert_eq!(
        printf(
            "idx={n}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[make_item("a")].iter(),
            &Some(make_item("a")),
            "q",
            "cq",
            false
        ),
        "idx=0"
    );
}

/// `{n}` with no current item expands to an empty string.
#[test]
fn test_printf_index_no_current() {
    assert_eq!(
        printf(
            "idx={n}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[].iter(),
            &None,
            "q",
            "cq",
            false
        ),
        "idx="
    );
}

/// `{+n}` joins all selected indices; `{+n:,}` uses an explicit delimiter.
#[test]
fn test_printf_plus_index() {
    let items = [make_item("a"), make_item("b")];
    assert_eq!(
        printf(
            "{+n:,}",
            &Regex::new(" ").unwrap(),
            "{}",
            &items.iter(),
            &Some(make_item("a")),
            "q",
            "cq",
            false
        ),
        "0,0"
    );
}

/// `{+n}` with no selection falls back to the current item's index.
#[test]
fn test_printf_plus_index_fallback_to_current() {
    assert_eq!(
        printf(
            "{+n}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[].iter(),
            &Some(make_item("x")),
            "q",
            "cq",
            false
        ),
        "0"
    );
}

/// `{+FIELD}` expands a field range across every selected item.
#[test]
fn test_printf_plus_field_range() {
    let items = [make_item("a b c"), make_item("d e f")];
    assert_eq!(
        printf(
            "{+2:,}",
            &Regex::new(" ").unwrap(),
            "{}",
            &items.iter(),
            &Some(make_item("a b c")),
            "q",
            "cq",
            false
        ),
        "b,e"
    );
}

/// An unparsable `{+FIELD}` range is left verbatim and logged.
#[test]
fn test_printf_plus_invalid_field() {
    assert_eq!(
        printf(
            "{+zz}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[make_item("a b")].iter(),
            &Some(make_item("a b")),
            "q",
            "cq",
            false
        ),
        "{+zz}"
    );
}

/// An unparsable single-item `{FIELD}` range is left verbatim and logged.
#[test]
fn test_printf_invalid_field() {
    assert_eq!(
        printf(
            "{zz}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[make_item("a b")].iter(),
            &Some(make_item("a b")),
            "q",
            "cq",
            false
        ),
        "{zz}"
    );
}

/// Null bytes in item text are escaped to the literal `\0` sequence.
#[test]
fn test_printf_escapes_null_byte() {
    assert_eq!(
        printf(
            "{}",
            &Regex::new(" ").unwrap(),
            "{}",
            &[make_item("a\0b")].iter(),
            &Some(make_item("a\0b")),
            "q",
            "cq",
            false
        ),
        "a\\0b"
    );
}

/// Braces which are not placeholders are a part of the command and must stay in it, also when
/// another brace or a placeholder follows before the closing one.
#[test]
fn test_printf_keeps_other_braces() {
    let delimiter = Regex::new(" ").unwrap();
    for (pattern, expected) in [
        (
            "docker ps -f name={1} --format '{{.Status}}'",
            "docker ps -f name=a --format '{{.Status}}'",
        ),
        ("awk '{if ($1) {print}}' {}", "awk '{if ($1) {print}}' a b"),
        ("[ -f {} ] && { cat {}; }", "[ -f a b ] && { cat a b; }"),
        ("{ cat {1} ${x}; }", "{ cat a ${x}; }"),
        (r#"{"query":{q},"n":{"id":1}}"#, r#"{"query":q,"n":{"id":1}}"#),
        ("{{}} {{{2}}} {", "{a b} {{b}} {"),
    ] {
        assert_eq!(
            printf(
                pattern,
                &delimiter,
                "{}",
                &[make_item("a b")].iter(),
                &Some(make_item("a b")),
                "q",
                "cq",
                false
            ),
            expected
        );
    }
}

#[test]
fn test_printf_selection_fallback() {
    let delimiter = Regex::new(",").unwrap();
    let expand = |pattern, items: &[MatchedItem], current| {
        printf(pattern, &delimiter, "{}", &items.iter(), current, "", "", true)
    };
    let q = quote_shell_arg;
    let current = Some(make_item("a,b"));
    for (pattern, on_current, on_none) in [
        ("{+}", q("a,b"), q("")),
        ("{+2}", q("b"), q("")),
        ("{+2:;}", q("b"), q("")),
        ("{+n}", "0".to_string(), q("")),
        ("{n}", "0".to_string(), q("")),
    ] {
        assert_eq!(expand(pattern, &[], &current), on_current, "{pattern}");
        assert_eq!(expand(pattern, &[], &None), on_none, "{pattern}");
    }
    // A selected empty item is still a selection
    assert_eq!(expand("{+:;}", &[make_item("")], &current), q(""));
}

/// Command arguments are trimmed like in fzf, other output is not.
#[test]
fn test_printf_field_whitespace() {
    let delimiter = Regex::new(",").unwrap();
    let expand = |pattern, quote_args| {
        let current = Some(make_item(" a , b "));
        printf(pattern, &delimiter, "{}", &[].iter(), &current, "", "", quote_args)
    };
    assert_eq!(expand("{2}", true), quote_shell_arg("b"));
    assert_eq!(expand("{+1:;}", true), quote_shell_arg("a"));
    assert_eq!(expand("{s2}", true), quote_shell_arg(" b "));
    assert_eq!(expand("{}", true), quote_shell_arg(" a , b "));
    assert_eq!(expand("{2}", false), " b ");
}

#[test]
fn test_printf_multiple_fields() {
    let delimiter = Regex::new(",").unwrap();
    let current = Some(make_item("a,b,c"));
    let expand = |pattern| printf(pattern, &delimiter, "{}", &[].iter(), &current, "", "", false);
    for (pattern, expected) in [
        ("{1,3}", "a,c"),
        ("{3,1}", "ca"),
        ("{2..,1}", "b,ca"),
        ("{1,9}", "a"),
        ("{8,9}", ""),
    ] {
        assert_eq!(expand(pattern), expected, "{pattern}");
    }

    // The content of a field can match the delimiter once it is out of its context
    let delimiter = Regex::new("^b|,").unwrap();
    for pattern in ["{2}", "{9,2}", "{2,9}"] {
        let current = Some(make_item("a,b"));
        let expanded = printf(pattern, &delimiter, "{}", &[].iter(), &current, "", "", false);
        assert_eq!(expanded, "b", "{pattern}");
    }
}

#[test]
fn test_printf_raw() {
    let delimiter = Regex::new(",").unwrap();
    let items = [make_item("a b, c"), make_item("d")];
    let expand = |pattern, current| printf(pattern, &delimiter, "{}", &items.iter(), current, "", "", true);
    let current = Some(make_item("a b, c"));
    assert_eq!(expand("{r} {r2} {+r} {+r1:;}", &current), "a b, c c a b, c d a b;d");
    assert_eq!(expand("[{r}]", &None), "[]");
}

#[test]
fn test_printf_query_fields() {
    let delimiter = Regex::new(",").unwrap();
    let expand = |pattern, query| printf(pattern, &delimiter, "{}", &[].iter(), &None, query, "", true);
    for (pattern, expected) in [
        ("{q:1}", "foo"),
        ("{q:2..}", "b,r  baz"),
        ("{q:-1}", "baz"),
        ("{q:s1}", "foo "),
        ("{q:3,1}", "baz foo"),
        ("{q:9}", ""),
    ] {
        assert_eq!(
            expand(pattern, " foo b,r  baz "),
            quote_shell_arg(expected),
            "{pattern}"
        );
    }
    assert_eq!(expand("{q:1}", ""), quote_shell_arg(""));
    // Like the item fields, only trimmed in commands
    let output = printf("{q:1}", &delimiter, "{}", &[].iter(), &None, "foo bar", "", false);
    assert_eq!(output, "foo ");
}

#[test]
fn test_expand_matched_items() {
    let delimiter = Regex::new(" ").unwrap();
    let expand = |pattern, items: &[&'static str]| {
        let matched = || items.iter().map(|s| make_item(s)).collect();
        let current = Some(make_item("x"));
        expand_template(
            pattern,
            &delimiter,
            "{}",
            &[].iter(),
            current.as_ref(),
            matched,
            "",
            "",
            true,
        )
    };
    let q = quote_shell_arg;
    assert_eq!(expand("{*}", &["a 1", "b 2"]), format!("{} {}", q("a 1"), q("b 2")));
    assert_eq!(expand("{*2:,} {*n}", &["a 1", "b 2"]), format!("{} 0 0", q("1,2")));
    // Unlike `{+}`, there is no fallback to the current item
    assert_eq!(expand("[{*}]", &[]), "[]");
}
