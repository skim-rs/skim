//! Non-interactive CLI integration tests.
//!
//! These spawn the real `sk` binary in modes that exit without a TTY (filter
//! mode, shell-completion, man-page, and the various `--print-*` / output
//! flags). Because the binary is the instrumented `llvm-cov-target` build under
//! coverage, they exercise `bin/main.rs` and `skim.rs`'s non-interactive paths.
//!
//! The binary is spawned directly (no shell), so the tests are cross-platform.
//! `env_clear()` is intentionally NOT used so that `LLVM_PROFILE_FILE` (set by
//! cargo-llvm-cov) is inherited by the child and its coverage is recorded; only
//! the `SKIM_*` vars are removed explicitly.
#![allow(missing_docs, clippy::pedantic)]

#[allow(dead_code)]
mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::SK;

fn sk_bin() -> &'static str {
    SK
}

/// Spawn the binary with explicit argv and env, feeding `pipe_input` on stdin.
/// Returns `(exit_code, stdout, stderr)`.
fn run_sk_argv(pipe_input: &str, argv: &[&str], envs: &[(&str, &str)]) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(sk_bin());
    cmd.args(argv);
    run_sk_command(cmd, pipe_input, envs)
}

fn run_sk_command(mut cmd: Command, pipe_input: &str, envs: &[(&str, &str)]) -> (Option<i32>, String, String) {
    cmd.env_remove("SKIM_DEFAULT_OPTIONS")
        .env_remove("SKIM_DEFAULT_COMMAND")
        .env_remove("SKIM_OPTIONS_FILE")
        .env_remove("SKIM_LOG")
        .env_remove("SKIM_LOG_FILE")
        .stdin(if pipe_input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }

    let mut child = cmd.spawn().expect("failed to spawn sk");
    if !pipe_input.is_empty() {
        // The callers write escapes (`\n`) the way `printf` once interpreted them.
        let input = pipe_input
            .replace("\\n", "\n")
            .replace("\\t", "\t")
            .replace("\\0", "\0");
        // `sk` can exit before it reads stdin (e.g. on an option error), so a broken pipe is fine.
        if let Err(e) = child.stdin.take().expect("stdin piped").write_all(input.as_bytes())
            && e.kind() != std::io::ErrorKind::BrokenPipe
        {
            panic!("write stdin: {e}");
        }
    }
    let out = child.wait_with_output().expect("failed to wait on sk");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Convenience wrapper: tokenize a space-separated `args` string (shell-style)
/// and run with no extra env. Use [`run_sk_argv`] directly when an argument may
/// contain spaces (e.g. a temp-file path).
fn run_sk(pipe_input: &str, args: &str) -> (Option<i32>, String, String) {
    let argv = shlex::split(args).expect("args should tokenize");
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    run_sk_argv(pipe_input, &refs, &[])
}

#[test]
fn disabled_items_are_not_printed_in_filter_mode() {
    let (code, stdout, stderr) = run_sk("enabled\\ndisabled", "--filter '' --disable-pattern '^disabled$'");
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(stdout, "enabled\n");
}

#[test]
fn exit_status_depends_only_on_output_items() {
    for (input, args, status, expected) in [
        // Filter mode.
        ("a\\nb", "--filter a", 0, "a\n"),
        ("a\\nb", "--filter z", 1, ""),
        ("", "--filter ''", 1, ""),
        ("\\n", "--filter ''", 0, "\n"),
        // Disabled matches do not count, wherever they are.
        ("a\\nab", "--filter a --disable-pattern a", 1, ""),
        ("a\\nab", "--filter a --disable-pattern '^a$'", 0, "ab\n"),
        ("a\\nab", "--filter a --disable-pattern b", 0, "a\n"),
        // Text around the items does not count.
        ("a", "--filter z --print-query", 1, "z\n"),
        ("a", "--filter z --print-current", 1, "\n"),
        (
            "a",
            "--filter a --disable-pattern a --print-query --print-current",
            1,
            "a\n\n",
        ),
        // A custom format uses the selected items instead of the match list.
        ("a\\nb", "--filter a --output-format '{+}'", 0, "a\n"),
        ("a\\nb", "--filter z --output-format x", 1, "x\n"),
        ("a", "--filter a --disable-pattern a --output-format x", 1, "x\n"),
        // Without the filter mode.
        ("a\\nb", "--select-1 -q a", 0, "a\n"),
        ("a\\nb", "--exit-0 -q z", 1, ""),
        ("a\\nb", "--exit-0 -q z --print-query", 1, "z\n"),
    ] {
        let (code, stdout, stderr) = run_sk(input, args);
        assert_eq!((code, stdout.as_str()), (Some(status), expected), "{args}: {stderr}");
        assert_eq!(stderr, "", "{args}");
    }
}

/// Only a closed pipe is ignored: other write errors still fail, before the history is saved.
#[cfg(target_os = "linux")]
#[test]
fn output_write_error_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("history");
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "exec \"$@\" > /dev/full", "sh", sk_bin()]).args([
        "--filter",
        "a",
        "--history",
        history.to_str().unwrap(),
    ]);
    let (code, _, stderr) = run_sk_command(cmd, "a", &[]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("No space left on device"), "{stderr}");
    assert!(!history.exists());
}

#[cfg(unix)]
#[test]
fn show_cmd_error_includes_command_stderr() {
    for (extra, expected) in [(vec![], ""), (vec!["--show-cmd-error"], "command-error\n")] {
        let mut args = vec!["-i", "--cmd", "echo command-error >&2; exit 1", "--filter", ""];
        args.extend(extra);
        let (_, stdout, _) = run_sk_argv("", &args, &[]);
        assert_eq!(stdout, expected);
    }
}

#[test]
fn margin_rejects_invalid_cli_values() {
    for value in ["-1", "101%", "1,,2", "1,2,3,4,5"] {
        let (code, _, stderr) = run_sk_argv("item", &["--filter", "", "--margin", value], &[]);
        assert_eq!(code, Some(2), "{value}: {stderr}");
    }
}

#[test]
fn zero_history_limits_write_empty_files() {
    let dir = tempfile::tempdir().unwrap();
    for (history_flag, size_flag) in [("--history", "--history-size"), ("--cmd-history", "--cmd-history-size")] {
        let path = dir.path().join("history");
        std::fs::write(&path, "old\nentries\n").unwrap();
        let (code, _, stderr) = run_sk_argv(
            "item",
            &[
                "--select-1",
                "-q",
                "item",
                history_flag,
                path.to_str().unwrap(),
                size_flag,
                "0",
            ],
            &[],
        );
        assert_eq!(code, Some(0), "{stderr}");
        assert_eq!(std::fs::read(path).unwrap(), b"");
    }
}

#[test]
fn print_current_strips_ansi_unless_disabled() {
    for (extra, expected) in [
        (vec![], "red\nred\n"),
        (vec!["--no-strip-ansi"], "\x1b[31mred\x1b[0m\n\x1b[31mred\x1b[0m\n"),
    ] {
        let mut args = vec!["--ansi", "--select-1", "--print-current", "-q", "red"];
        args.extend(extra);
        let (code, stdout, stderr) = run_sk_argv("\x1b[31mred\x1b[0m", &args, &[]);
        assert_eq!(code, Some(0), "{stderr}");
        assert_eq!(stdout, expected);
    }
}

#[test]
fn filter_mode_prints_matches() {
    // `-f` runs filter mode: no TUI, matched lines printed to stdout, exit 0.
    let (code, stdout, _) = run_sk("apple\\nbanana\\ncherry", "-f a");
    assert_eq!(code, Some(0));
    // 'apple' and 'banana' contain 'a'; 'cherry' does not.
    assert_eq!(stdout, "apple\nbanana\n");
}

#[test]
fn filter_mode_prints_current_before_matches() {
    for (input, args) in [
        ("abc\\nxyz", "--filter abc --print-current"),
        (
            "disabled\\nabc",
            "--filter '' --disable-pattern '^disabled$' --print-current",
        ),
    ] {
        let (code, stdout, stderr) = run_sk(input, args);
        assert_eq!(code, Some(0), "{stderr}");
        assert_eq!(stdout, "abc\nabc\n");
    }
}

#[test]
fn filter_mode_no_match_exits_with_status_1() {
    let (code, stdout, stderr) = run_sk_argv("apple\nbanana\n", &["-f", "zzz"], &[]);
    assert_eq!(code, Some(1), "{stderr}");
    assert_eq!(stdout, "");
}

#[test]
fn filter_mode_smart_case_ignores_uncased_query_characters() {
    let (code, stdout, _) = run_sk("ABC-123", "--filter c-1");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "ABC-123\n");
}

#[test]
fn filter_mode_case_aliases_change_which_items_match() {
    for (args, expected) in [
        ("--filter A --no-ignore-case --ignore-case", "A\na\n"),
        ("--filter a --case=ignore --no-ignore-case", "a\n"),
        ("--filter A --ignore-case --smart-case", "A\n"),
        ("--filter a --no-ignore-case --smart-case", "A\na\n"),
    ] {
        let (code, stdout, stderr) = run_sk("A\\na\\nb", &format!("--no-sort {args}"));
        assert_eq!(code, Some(0), "{args}: {stderr}");
        assert_eq!(stdout, expected, "{args}");
    }
}

#[test]
fn filter_mode_literal_and_normalize_follow_argument_order() {
    for (flags, expected) in [
        ("--normalize --literal", "cafe\n"),
        ("--literal --normalize", "café\ncafe\n"),
    ] {
        let (code, stdout, stderr) = run_sk("café\\ncafe\\ntea", &format!("--filter cafe --no-sort {flags}"));
        assert_eq!(code, Some(0), "{flags}: {stderr}");
        assert_eq!(stdout, expected, "{flags}");
    }
}

#[test]
fn filter_mode_empty_query_matches_all() {
    let (code, stdout, _) = run_sk("one\\ntwo\\nthree", "-f ''");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "one\ntwo\nthree\n");
}

#[test]
fn filter_mode_with_print_query() {
    // --print-query prepends the query line to the output.
    let (code, stdout, _) = run_sk("apple\\nbanana", "-f a --print-query");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "a\napple\nbanana\n");
}

#[test]
fn filter_mode_with_print0() {
    // --print0 separates output records with NUL instead of newline.
    let (code, stdout, _) = run_sk("apple\\nbanana", "-f a --print0");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "apple\0banana\0");
}

#[test]
fn filter_mode_inverse_query_checks_every_nth_field() {
    // `--nth 1,2` gives each item two matching ranges. An inverse query must
    // reject an item when ANY of them contains the term, not just the first one.
    let (code, stdout, _) = run_sk_argv("foo bar\nqux bar\n", &["-f", "!foo", "--nth", "1,2"], &[]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "qux bar\n");

    // The term sitting in the second field must be caught too.
    let (code, stdout, _) = run_sk_argv("bar foo\nbar qux\n", &["-f", "!foo", "--nth", "1,2"], &[]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "bar qux\n");
}

#[test]
fn filter_mode_suffix_anchor_respects_nth() {
    // A field that is not the last one is followed by a delimiter. A query anchored
    // with `$` must be checked against the end of the field, not that delimiter.
    // (options, input, expected output), each run with `--nth 1`.
    let cases: [(&[&str], &str, &str); 4] = [
        (&["-f", ".md$"], "a.md b\nb a.md", "a.md b\n"),
        (&["-f", ".md$", "-d", ","], "a.md,b\nb,a.md", "a.md,b\n"),
        (&["-f", "^a$"], "a b\nab a", "a b\n"),
        (&["--regex", "-f", "md$", "-d", ","], "a.md,b\nb,a.md", "a.md,b\n"),
    ];
    for (options, input, expected) in cases {
        let argv = [&["--nth", "1"], options].concat();
        let (code, stdout, _) = run_sk_argv(input, &argv, &[]);
        assert_eq!((code, stdout.as_str()), (Some(0), expected), "{options:?}");
    }
}

#[test]
fn filter_mode_no_sort_preserves_input_order() {
    // Workers grab 4096-item chunks from a shared queue, so with enough items
    // each worker processes several chunks and the concatenation order of
    // worker results is nondeterministic. --no-sort must restore input order.
    let input: String = (0..50_000).map(|i| format!("item{i:06} x\n")).collect();
    let expected: Vec<String> = (0..50_000).map(|i| format!("item{i:06} x")).collect();
    let (code, stdout, _) = run_sk_argv(&input, &["--no-sort", "-f", "x"], &[]);
    assert_eq!(code, Some(0));
    let lines: Vec<String> = stdout.lines().map(String::from).collect();
    assert_eq!(lines.len(), expected.len());
    let first_mismatch = lines.iter().zip(&expected).position(|(a, b)| a != b);
    assert!(
        first_mismatch.is_none(),
        "output diverges from input order at line {first_mismatch:?}"
    );
}

#[test]
fn filter_mode_normalize_respects_nth() {
    let input = "café bar\nbar café\n";
    for (query, expected) in [("cafe", "bar café\n"), ("bar", "café bar\n"), ("!cafe", "café bar\n")] {
        let (code, stdout, _) = run_sk_argv(input, &["-f", query, "--nth", "2", "--normalize"], &[]);
        assert_eq!((code, stdout.as_str()), (Some(0), expected), "{query:?}");
    }
}

#[test]
fn with_nth_accepts_space_separated_negative_index() {
    // `--with-nth -1` (space form) used to be parsed as a missing value, while
    // `--nth -1` and `--with-nth=-1` both worked.
    let (code, stdout, stderr) = run_sk_argv("a b c", &["-f", "c", "--with-nth", "-1"], &[]);
    assert_eq!(code, Some(0), "stderr: {stderr}");
    assert_eq!(stdout.trim_end(), "a b c");

    // The space form and the `=` form must agree.
    let (code_eq, stdout_eq, _) = run_sk_argv("a b c", &["-f", "c", "--with-nth=-1"], &[]);
    assert_eq!((code, stdout), (code_eq, stdout_eq));
}

#[test]
fn nth_index_past_i32_does_not_fall_back_to_field_1() {
    // An index too large for i32 used to fail to parse and silently become field 1,
    // so `--nth <huge>` matched the first field instead of matching nothing.
    let (code_huge, out_huge, _) = run_sk_argv("a b c", &["-f", "a", "--nth", "2147483648"], &[]);
    let (code_oob, out_oob, _) = run_sk_argv("a b c", &["-f", "a", "--nth", "5"], &[]);
    assert_eq!((code_huge, out_huge.as_str()), (code_oob, out_oob.as_str()));
    assert_eq!(code_huge, Some(1), "an out-of-range field must match nothing");
    assert!(out_huge.is_empty());

    // Same for the `{N}` field syntax in --output-format. Assert the exit status and
    // stderr too, so an empty stdout can't pass by way of the placeholder erroring out.
    for placeholder in ["{2147483648}", "{-2147483649}"] {
        let (code, out, err) = run_sk_argv("a b c", &["-1", "-q", "a", "--output-format", placeholder], &[]);
        assert_eq!(code, Some(0), "{placeholder}: stderr: {err}");
        assert_eq!(err, "", "{placeholder} should not error");
        assert_eq!(out, "\n", "{placeholder} should render an empty field");
    }
}

#[test]
fn pathname_tiebreak_is_not_broken_by_a_non_ascii_directory() {
    // `path_name_offset` used to be a byte offset while `Rank::begin` is a char
    // index, so a multi-byte directory component inflated the PathName score and
    // pushed the filename match below the directory match.
    let (code, stdout, stderr) = run_sk_argv("ééééé/a\na/xxxxx\n", &["-f", "a", "--scheme", "path"], &[]);
    assert_eq!(code, Some(0), "stderr: {stderr}");
    assert_eq!(
        stdout.lines().next(),
        Some("ééééé/a"),
        "the filename match must rank first, got: {stdout:?}"
    );

    // The all-ASCII shape of the same input already ranked correctly; both must agree.
    let (_, ascii_stdout, _) = run_sk_argv("eeeee/a\na/xxxxx\n", &["-f", "a", "--scheme", "path"], &[]);
    assert_eq!(ascii_stdout.lines().next(), Some("eeeee/a"));
}

#[test]
fn exact_and_regex_tiebreaks_count_chars_not_bytes() {
    // In "éééééfoo/bar", "foo" is in the directory at char 5 (byte 10) while "/" is
    // at char 8 (path_name_offset = 9). ExactEngine and RegexEngine must report char
    // indices for Rank::begin/end so filename matches ("abc/foo") still rank first.
    let path_input = "éééééfoo/bar\nabc/foo\n";
    let ascii_path_input = "eeeeefoo/bar\nabc/foo\n";
    for args in [
        &["-f", "foo", "-e", "--scheme", "path"][..],
        &["-f", "'foo", "--scheme", "path"][..],
        &["-f", "foo", "--regex", "--scheme", "path"][..],
    ] {
        let (code, stdout, stderr) = run_sk_argv(path_input, args, &[]);
        assert_eq!(code, Some(0), "{args:?}: {stderr}");
        let (_, ascii_stdout, _) = run_sk_argv(ascii_path_input, args, &[]);
        assert_eq!(
            stdout.lines().next(),
            Some("abc/foo"),
            "{args:?}: filename match must outrank directory match, got: {stdout:?}"
        );
        assert_eq!(ascii_stdout.lines().next(), Some("abc/foo"));
    }

    // "世a" matches 'a' at char 1 (byte 3); "xxa" matches 'a' at char 2 (byte 2).
    // Begin and end tiebreaks must rank "世a" before "xxa".
    for args in [
        &["-f", "a", "-e", "--tiebreak=begin"][..],
        &["-f", "a", "-e", "--tiebreak=end"][..],
        &["-f", "a", "--regex", "--tiebreak=begin"][..],
        &["-f", "a", "--regex", "--tiebreak=end"][..],
        &["-f", "y 'a", "--tiebreak=begin"][..],
    ] {
        let input = if args[1] == "y 'a" {
            "世a y\nxxa y\n"
        } else {
            "世a\nxxa\n"
        };
        let expected_first = input.lines().next();
        let (code, stdout, stderr) = run_sk_argv(input, args, &[]);
        assert_eq!(code, Some(0), "{args:?}: {stderr}");
        assert_eq!(
            stdout.lines().next(),
            expected_first,
            "{args:?}: expected {expected_first:?} first, got: {stdout:?}"
        );
    }
}

#[test]
fn inverse_term_keeps_the_position_tiebreaks() {
    // `!zzz` excludes nothing here, so it must not change the order either.
    for (input, option, expected) in [
        ("x foo\nfoo x\n", "--tiebreak=begin", "foo x\nx foo\n"),
        ("foo/a\nsrc/lib/foo\n", "--scheme=path", "src/lib/foo\nfoo/a\n"),
    ] {
        for query in ["foo", "foo !zzz", "!zzz foo"] {
            let (code, stdout, stderr) = run_sk_argv(input, &["-e", option, "-f", query], &[]);
            assert_eq!(code, Some(0), "stderr: {stderr}");
            assert_eq!(stdout, expected, "{option} {query}");
        }
    }
}

#[test]
fn select_1_with_output_format() {
    // --output-format renders the selected item through the printf branch.
    let (code, stdout, _) = run_sk("1\\n2\\n3", "--select-1 -q 3 --output-format '{}'");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "3\n");
}

#[test]
fn output_format_keeps_braces_around_placeholders() {
    let format = r#"{"query":{q},"line":{"text":"{}"}}"#;
    let (code, stdout, _) = run_sk_argv("1\n2\n3", &["--select-1", "-q", "3", "--output-format", format], &[]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout.trim_end(), r#"{"query":3,"line":{"text":"3"}}"#);
}

#[test]
fn inherited_popup_backend_keeps_normal_output() {
    for marker in ["tmux", "zellij", "tmux:0", "zellij:0"] {
        let (code, stdout, stderr) = run_sk_argv("foo", &["--filter", "foo"], &[("_SKIM_POPUP", marker)]);
        assert_eq!(code, Some(0), "{stderr}");
        assert_eq!(stdout, "foo\n");
    }
}

#[cfg(unix)]
#[test]
fn popup_child_logs_do_not_change_protocol_stdout() {
    let run_popup_child = |argv: &[&str], envs: &[(&str, &str)]| {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "_SKIM_POPUP=tmux:$$ exec \"$@\"", "sh", sk_bin()])
            .args(argv);
        run_sk_command(cmd, "foo", envs)
    };
    let argv = ["--filter", "foo"];
    let (code, quiet, stderr) = run_popup_child(&argv, &[]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(quiet.starts_with("3:foo"));
    let (code, logged, stderr) = run_popup_child(&argv, &[("SKIM_LOG", "debug")]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("result:"));
    assert_eq!(logged, quiet);

    let argv = ["--select-1", "--query", "foo"];
    let (code, stdout, stderr) = run_popup_child(&argv, &[("SKIM_LOG", "debug")]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.starts_with("3:foo"));
    assert!(stderr.is_empty(), "{stderr}");
}

#[test]
fn filter_mode_output_format_current_item_is_empty() {
    // `{}` expands to the *current* (highlighted) item, just like in previews.
    // Filter mode has no interactive cursor, so there is no current item and the
    // token expands to nothing — only the trailing record separator is emitted.
    let (code, stdout, _) = run_sk("apple\\nbanana", "-f a --output-format '{}'");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "\n", "`{{}}` has no current item in filter mode");
}

#[test]
fn filter_mode_output_format_all_items_token() {
    // `{+}` expands to every matched item, so it works in filter mode where
    // there is no single current item.
    let (code, stdout, _) = run_sk("apple\\nbanana\\ncherry", "-f a --output-format '{+}'");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "apple banana\n");
}

#[test]
fn select_1_writes_history_file() {
    // A history file records the query on exit (covers write_history_to_file in
    // the real binary).
    let dir = tempfile::tempdir().unwrap();
    let hist = dir.path().join("history");
    let hist_path = hist.to_str().unwrap();
    // Pass argv explicitly: the temp path may contain spaces on some platforms.
    let (code, _stdout, _) = run_sk_argv("1\\n2\\n3", &["--select-1", "-q", "3", "--history", hist_path], &[]);
    assert_eq!(code, Some(0));
    assert_eq!(std::fs::read_to_string(&hist).unwrap(), "3");
}

#[test]
fn select_1_print_current() {
    // --print-current prints the current item line before the selected items.
    let (code, stdout, _) = run_sk("1\\n2\\n3", "--select-1 -q 3 --print-current");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "3\n3\n");
}

#[test]
fn log_file_initializes_logger() {
    // --log-file routes env_logger to a file (covers init_logger's Pipe target
    // and builder). SKIM_LOG=trace makes the run actually emit records.
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("sk.log");
    let log_path = log.to_str().unwrap();
    let (code, _stdout, _) = run_sk_argv(
        "1\\n2\\n3",
        &["--select-1", "-q", "3", "--log-file", log_path, "--log-level", "trace"],
        &[],
    );
    assert_eq!(code, Some(0));
    // The log file was created by the file target.
    assert!(std::fs::read_to_string(&log).unwrap().contains("TRACE"));
}

#[test]
fn shell_completion_bash() {
    // --shell bash generates a completion script and exits 0 without reading stdin.
    let (code, stdout, _) = run_sk("", "--shell bash");
    assert_eq!(code, Some(0));
    assert!(stdout.starts_with("_sk()"));
    assert!(stdout.contains("complete -F _sk"));
}

#[test]
fn shell_completion_with_key_bindings() {
    // --shell zsh together with --shell-bindings emits bindings too.
    let (code, stdout, _) = run_sk("", "--shell zsh --shell-bindings");
    assert_eq!(code, Some(0));
    assert!(stdout.starts_with("#compdef sk"));
    assert!(stdout.contains("__skimcmd"));
}

#[test]
fn man_page_generation() {
    // --man writes the man page to stdout and exits 0.
    let (code, stdout, _) = run_sk("", "--man");
    assert_eq!(code, Some(0));
    assert!(stdout.contains(".TH sk 1"));
}

#[test]
fn select_1_prints_all_metadata_flags() {
    // A single matching item with select-1 exits without the TUI and prints all
    // the requested metadata lines (query, cmd, header, score).
    let (code, stdout, _) = run_sk(
        "1\\n2\\n3",
        "--select-1 -q 3 --print-query --print-cmd --print-header --print-score",
    );
    assert_eq!(code, Some(0));
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 5, "got {stdout:?}");
    assert_eq!(lines[0], "3");
    assert_eq!(lines[1], skim::SKIM_DEFAULT_COMMAND);
    assert_eq!(lines[2], "");
    assert_eq!(lines[3], "3");
    assert!(lines[4].parse::<i32>().is_ok(), "score line: {:?}", lines[4]);
}

#[test]
fn version_flag_exits_zero() {
    let (code, stdout, _) = run_sk("", "--version");
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("sk {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_flag_exits_zero() {
    let (code, stdout, _) = run_sk("", "--help");
    assert_eq!(code, Some(0));
    assert!(stdout.contains("Usage: sk"));
    assert!(stdout.contains("--filter"));
}

#[test]
fn invalid_delimiter_exits_with_hint() {
    for (delimiter, literal) in [
        ("\\", r"\\"),
        (r"\xGG", r"\\xGG"),
        (r"\x0", r"\\x0"),
        ("(", r"\("),
        ("[", r"\["),
    ] {
        let (code, stdout, stderr) = run_sk_argv("a", &["--filter", "a", "--delimiter", delimiter], &[]);
        assert_eq!(code, Some(2), "{delimiter}: {stderr}");
        assert_eq!(stdout, "", "{delimiter}");
        assert!(stderr.contains("--delimiter"), "{stderr}");
        assert!(stderr.contains(&format!("use '{literal}'")), "{stderr}");

        // The suggested delimiter must work.
        let (code, _, stderr) = run_sk_argv("a", &["--filter", "a", "--delimiter", literal], &[]);
        assert_eq!(code, Some(0), "{literal}: {stderr}");
    }
}

#[test]
fn invalid_flag_exits_with_error() {
    // An unknown flag makes clap print usage and exit non-zero (main()'s
    // `from_env` error path).
    let (code, _stdout, stderr) = run_sk("", "--definitely-not-a-real-flag");
    assert_ne!(code, Some(0));
    assert!(!stderr.is_empty());
}
