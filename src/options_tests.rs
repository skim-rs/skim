//! Unit tests for [`super::SkimOptions`] — primarily the `build()` finalizer
//! and history initialization, which apply defaults and cross-option rules.

use super::*;
use crate::field::FieldRange;
use crate::item::RankCriteria;
use crate::tui::statusline::InfoDisplay;

#[test]
fn separator_is_opt_in_and_available_to_library_users() {
    assert!(SkimOptions::default().separator.is_none());
    let options = SkimOptionsBuilder::default().separator("─").build().unwrap();
    assert_eq!(options.separator.as_deref(), Some("─"));
    let options = SkimOptionsBuilder::default()
        .separator("─")
        .no_separator(true)
        .build()
        .unwrap();
    assert!(options.separator.is_none());
    let options = SkimOptionsBuilder::default().separator("").build().unwrap();
    assert!(options.separator.is_none());
}

#[test]
fn separator_flags_override_in_argument_order() {
    assert!(
        merge(None, Some("--separator=─ --no-separator"), None)
            .build()
            .separator
            .is_none()
    );
    assert_eq!(
        merge(None, Some("--no-separator --separator=─"), None)
            .build()
            .separator
            .as_deref(),
        Some("─")
    );
    assert!(merge(None, Some("--separator="), None).build().separator.is_none());
}

/// Helper: invoke the env-free arg merger with `prog = "sk"` and no real CLI args.
fn merge(
    options_file_content: Option<&[u8]>,
    default_options: Option<&str>,
    default_command: Option<&str>,
) -> SkimOptions {
    SkimOptions::merge_args_and_parse(
        "sk".to_string(),
        options_file_content,
        default_options,
        std::iter::empty(),
        default_command.map(str::to_string),
    )
    .expect("options should parse")
}

#[test]
fn min_height_accepts_a_non_negative_row_count() {
    assert_eq!(super::parse_min_height("60"), Ok(60));
    assert_eq!(
        SkimOptionsBuilder::default()
            .min_height("60")
            .build()
            .unwrap()
            .min_height,
        "60"
    );
}

#[test]
fn min_height_rejects_non_integers() {
    for value in ["-1", "30%", "many"] {
        assert_eq!(
            super::parse_min_height(value),
            Err("min-height needs to be a non-negative integer".to_string())
        );
    }
}

#[cfg(feature = "cli")]
#[test]
fn cli_min_height_uses_custom_error() {
    for value in ["-1", "30%"] {
        let error = SkimOptions::merge_args_and_parse(
            "sk".to_string(),
            None,
            None,
            ["--min-height".to_string(), value.to_string()],
            None,
        )
        .expect_err("invalid min-height must fail");

        assert!(
            error
                .to_string()
                .contains("min-height needs to be a non-negative integer")
        );
    }
}

#[test]
fn merge_uses_skim_default_command_when_no_cmd_flag() {
    // SKIM_DEFAULT_COMMAND fills `cmd` when neither --cmd nor a pipe is given.
    let opts = merge(None, None, Some("echo hello"));
    assert_eq!(opts.cmd.as_deref(), Some("echo hello"));
}

#[test]
fn merge_falls_back_to_builtin_default_command() {
    // With SKIM_DEFAULT_COMMAND unset, the built-in default is used.
    let opts = merge(None, None, None);
    assert_eq!(opts.cmd.as_deref(), Some(crate::SKIM_DEFAULT_COMMAND));
}

#[test]
fn merge_explicit_cmd_flag_overrides_default_command() {
    // An explicit --cmd wins over SKIM_DEFAULT_COMMAND.
    let opts = SkimOptions::merge_args_and_parse(
        "sk".to_string(),
        None,
        Some("--cmd 'echo flag'"),
        std::iter::empty(),
        Some("echo env".to_string()),
    )
    .expect("options should parse");
    assert_eq!(opts.cmd.as_deref(), Some("echo flag"));
}

#[test]
fn merge_applies_skim_default_options() {
    // SKIM_DEFAULT_OPTIONS is shlex-split and merged into the args.
    let opts = merge(None, Some("--prompt 'XXX '"), None);
    assert_eq!(opts.prompt, "XXX ");
}

#[test]
fn merge_applies_options_file_and_strips_comments() {
    // A full-line `# Preview` comment and a trailing `# Preview window` comment
    // are removed; the surviving flags must still parse cleanly.
    let content = b"# Preview\n\
--preview 'echo {}'\n\
--preview-window 'left:30%' # Preview window\n\
--prompt '>> '\n";
    let opts = merge(Some(content), None, None);
    assert_eq!(opts.preview.as_deref(), Some("echo {}"));
    assert_eq!(opts.prompt, ">> ");
}

#[test]
fn merge_options_file_comment_stripper_is_not_quote_aware() {
    // Known limitation (matches historical behavior): the `#` stripper runs
    // before shlex and does not understand quotes, so a `#` inside a quoted
    // value starts a comment. `'## '` therefore collapses to `'# '`.
    let opts = merge(Some(b"--prompt '## '\n"), None, None);
    assert_eq!(opts.prompt, "# ");
}

#[test]
fn merge_keeps_a_single_color_option() {
    let opts = merge(None, Some("--color=fg:1,hl:2"), None).build();
    assert_eq!(opts.color.as_deref(), Some("fg:1,hl:2"));
}

#[test]
fn merge_joins_repeated_color_options_in_order() {
    let opts = SkimOptions::merge_args_and_parse(
        "sk".to_string(),
        None,
        Some("--color=fg:1,hl:2 --color=pointer:3"),
        ["--color".to_string(), "hl:4".to_string()],
        None,
    )
    .expect("options should parse")
    .build();
    assert_eq!(opts.color.as_deref(), Some("fg:1,hl:2,pointer:3,hl:4"));
}

#[test]
fn build_appends_command_line_colors_to_a_configured_color() {
    let mut opts = merge(None, Some("--color=prompt:25"), None);
    opts.color = Some("matched:108".to_string());
    assert_eq!(opts.build().color.as_deref(), Some("matched:108,prompt:25"));
}

#[test]
fn merge_precedence_cli_args_override_default_options() {
    // CLI args come last, so they win over SKIM_DEFAULT_OPTIONS.
    let opts = SkimOptions::merge_args_and_parse(
        "sk".to_string(),
        None,
        Some("--prompt 'from-env '"),
        ["--prompt".to_string(), "from-cli ".to_string()],
        None,
    )
    .expect("options should parse");
    assert_eq!(opts.prompt, "from-cli ");
}

#[test]
fn build_no_height_forces_full_height() {
    let opts = SkimOptions {
        no_height: true,
        height: String::from("40%"),
        ..Default::default()
    }
    .build();
    assert_eq!(opts.height, "100%");
}

#[test]
fn build_multiline_default_separator() {
    let opts = SkimOptions {
        multiline: Some(None),
        read0: false,
        ..Default::default()
    }
    .build();
    assert_eq!(opts.multiline, Some(Some(String::from("\\n"))));
}

#[test]
fn build_multiline_read0_uses_newline_separator() {
    let opts = SkimOptions {
        multiline: Some(None),
        read0: true,
        ..Default::default()
    }
    .build();
    assert_eq!(opts.multiline, Some(Some(String::from("\n"))));
}

#[test]
fn build_reverse_sets_reverse_layout() {
    let opts = SkimOptions {
        reverse: true,
        ..Default::default()
    }
    .build();
    assert_eq!(opts.layout, TuiLayout::Reverse);
}

#[test]
fn build_no_scrollbar_clears_scrollbar() {
    let opts = SkimOptions {
        no_scrollbar: true,
        scrollbar: String::from("|"),
        ..Default::default()
    }
    .build();
    assert_eq!(opts.scrollbar, "");
}

#[test]
fn build_inline_info_sets_inline_display() {
    let opts = SkimOptions {
        inline_info: true,
        ..Default::default()
    }
    .build();
    assert_eq!(opts.info.display, InfoDisplay::Inline);
    assert!(opts.info.separator.is_some());
}

#[test]
fn build_no_info_hides_info() {
    let opts = SkimOptions {
        no_info: true,
        ..Default::default()
    }
    .build();
    assert_eq!(opts.info.display, InfoDisplay::Hidden);
    assert!(opts.info.separator.is_none());
}

#[test]
fn build_no_typos_disables_typos() {
    let opts = SkimOptions {
        no_typos: true,
        ..Default::default()
    }
    .build();
    assert_eq!(opts.typos, Typos::Disabled);
}

#[test]
fn build_no_border_forces_border_off() {
    let opts = SkimOptions {
        no_border: true,
        ..Default::default()
    }
    .build();
    assert!(matches!(opts.border, BorderType::ForceOff));
}

#[test]
fn build_filter_populates_query_when_absent() {
    let opts = SkimOptions {
        filter: Some(String::from("needle")),
        query: None,
        ..Default::default()
    }
    .build();
    assert_eq!(opts.query.as_deref(), Some("needle"));
}

#[test]
fn build_filter_does_not_override_existing_query() {
    let opts = SkimOptions {
        filter: Some(String::from("needle")),
        query: Some(String::from("explicit")),
        ..Default::default()
    }
    .build();
    assert_eq!(opts.query.as_deref(), Some("explicit"));
}

#[test]
fn build_scheme_path_adjusts_tiebreak() {
    let opts = SkimOptions {
        scheme: Some(MatchScheme::Path),
        ..Default::default()
    }
    .build();
    assert!(opts.last_match);
    assert_eq!(opts.tiebreak.first(), Some(&RankCriteria::Score));
    assert!(opts.tiebreak.contains(&RankCriteria::PathName));
}

#[test]
fn build_scheme_history_prepends_index() {
    let opts = SkimOptions {
        scheme: Some(MatchScheme::History),
        ..Default::default()
    }
    .build();
    assert_eq!(opts.tiebreak.first(), Some(&RankCriteria::Index));
}

#[test]
fn build_default_keymap_is_populated() {
    let opts = SkimOptions::default().build();
    assert!(!opts.keymap.is_empty());
}

#[test]
fn init_histories_reads_files() {
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    let qpath = dir.join(format!("skim_opt_test_query_{pid}.txt"));
    let cpath = dir.join(format!("skim_opt_test_cmd_{pid}.txt"));
    std::fs::write(&qpath, "q1\nq2\n").unwrap();
    std::fs::write(&cpath, "c1\nc2\n").unwrap();

    let mut opts = SkimOptions {
        history_file: Some(qpath.to_string_lossy().into_owned()),
        cmd_history_file: Some(cpath.to_string_lossy().into_owned()),
        ..Default::default()
    };
    opts.init_histories();

    assert!(opts.query_history.iter().any(|l| l == "q1"));
    assert!(opts.query_history.iter().any(|l| l == "q2"));
    assert!(opts.cmd_history.iter().any(|l| l == "c1"));
    assert!(opts.cmd_history.iter().any(|l| l == "c2"));

    let _ = std::fs::remove_file(&qpath);
    let _ = std::fs::remove_file(&cpath);
}

#[test]
fn build_history_file_adds_history_keybindings() {
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    let qpath = dir.join(format!("skim_opt_test_histbind_{pid}.txt"));
    std::fs::write(&qpath, "old query\n").unwrap();

    let opts = SkimOptions {
        history_file: Some(qpath.to_string_lossy().into_owned()),
        ..Default::default()
    }
    .build();

    assert!(
        opts.keymap
            .contains_key(&KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL))
    );
    assert!(
        opts.keymap
            .contains_key(&KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL))
    );

    let _ = std::fs::remove_file(&qpath);
}

/// Helper: parse real CLI args with no env influence.
fn parse_args(args: &[&str]) -> Result<SkimOptions, clap::Error> {
    SkimOptions::merge_args_and_parse(
        "sk".to_string(),
        None,
        None,
        args.iter().map(|s| (*s).to_string()),
        None,
    )
}

#[test]
fn negative_field_indices_parse_for_every_nth_flag() {
    // All three flags document the same `nth` syntax, which includes `-1` for the
    // last field; a space-separated negative value must not be read as a flag.
    for flag in ["--nth", "--with-nth", "--hide-nth"] {
        let opts = parse_args(&[flag, "-1"]).unwrap_or_else(|e| panic!("{flag} -1 failed to parse: {e}"));
        let got = match flag {
            "--nth" => &opts.nth,
            "--with-nth" => &opts.with_nth,
            _ => &opts.hide_nth,
        };
        assert_eq!(got, &vec!["-1".to_string()], "{flag}");
        assert_eq!(
            FieldRange::from_str(&got[0]),
            Some(FieldRange::Single(-1)),
            "{flag} should resolve to the last field"
        );
    }

    // ...and a negative index inside a comma-separated list.
    let opts = parse_args(&["--with-nth", "2,-1"]).expect("--with-nth 2,-1 should parse");
    assert_eq!(opts.with_nth, vec!["2".to_string(), "-1".to_string()]);
}

#[test]
fn popup_name_parses_and_border_label_is_its_alias() {
    let opts = parse_args(&["--popup", "--popup-name", "Command history"]).expect("--popup-name should parse");
    assert_eq!(opts.popup_name.as_deref(), Some("Command history"));

    // fzf compatibility: --border-label sets the same option.
    let opts = parse_args(&["--popup", "--border-label", "Command history"]).expect("--border-label should parse");
    assert_eq!(opts.popup_name.as_deref(), Some("Command history"));

    // Not set at all → backends fall back to their defaults.
    let opts = parse_args(&["--popup"]).expect("--popup should parse");
    assert_eq!(opts.popup_name, None);
}

/// Helper: parse `args` (shell-split) and finalize with `build()`.
fn parse(args: &str) -> SkimOptions {
    merge(None, Some(args), None).build()
}

#[test]
fn spinner_flags_override_in_argument_order() {
    assert_eq!(SkimOptions::default().spinner, DEFAULT_SPINNER);
    assert_eq!(parse("").spinner, DEFAULT_SPINNER);
    assert_eq!(parse("--spinner=-\\|/").spinner, "-|/");
    assert_eq!(parse("--spinner -\\|/").spinner, "-|/");
    assert_eq!(parse("--spinner=ab --no-spinner").spinner, "");
    assert_eq!(parse("--no-spinner --spinner=ab").spinner, "ab");
    assert_eq!(parse("--spinner=").spinner, "");
}

#[test]
fn case_aliases_override_in_argument_order() {
    assert_eq!(parse("--ignore-case").case, CaseMatching::Ignore);
    assert_eq!(parse("--no-ignore-case").case, CaseMatching::Respect);
    assert_eq!(parse("--case=ignore --smart-case").case, CaseMatching::Smart);
    assert_eq!(parse("--ignore-case --case=respect").case, CaseMatching::Respect);
    assert_eq!(parse("--ignore-case --no-ignore-case").case, CaseMatching::Respect);
}

#[test]
fn no_color_resets_colors_in_argument_order() {
    assert_eq!(parse("--color=light --no-color").color.as_deref(), Some("bw"));
    assert_eq!(parse("--no-color --color=light").color.as_deref(), Some("bw,light"));
    let opts = SkimOptions::merge_args_and_parse(
        "sk".to_string(),
        Some(b"--color=dark"),
        Some("--no-color"),
        ["--color=fg:4".to_string()],
        None,
    )
    .unwrap();
    assert_eq!(opts.build().color.as_deref(), Some("bw,fg:4"));
}

#[test]
fn fzf_compatibility_flags() {
    assert!(parse("--phony").disabled);
    assert!(!parse("--normalize --literal").normalize);
    assert!(parse("--literal --normalize").normalize);
    assert!(parse("--multiline --no-multi-line").multiline.is_none());
    assert!(parse("--no-multi-line --multiline").multiline.is_some());
    assert_eq!(parse("--threads=3").threads, Some(3));
    assert!(merge_args_err("--threads=0"));
    assert_eq!(parse("--scroll-off=2").scroll_off, 2);
    assert_eq!(parse("--ghost=hint").ghost.as_deref(), Some("hint"));
    assert_eq!(parse("--preview-label=lbl").preview_label.as_deref(), Some("lbl"));
    assert_eq!(parse("--ellipsis=..").ellipsis, "..");
}

fn merge_args_err(args: &str) -> bool {
    SkimOptions::merge_args_and_parse("sk".to_string(), None, Some(args), std::iter::empty(), None).is_err()
}
