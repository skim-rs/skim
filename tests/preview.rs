#![allow(missing_docs, clippy::pedantic)]

#[allow(dead_code)]
#[macro_use]
mod common;

#[cfg(unix)]
const PREVIEW: &str = "printf \"=%.0s\\n\" $(seq 1 1000)";
#[cfg(windows)]
const PREVIEW: &str = "for /l %i in (1,1,1000) do @echo =";

#[cfg(unix)]
insta_test!(preview_preserve_quotes, ["'\"ABC\"'"], &["--preview", "echo X{}X"], {
    @snap;
});

#[cfg(unix)]
insta_test!(preview_nul_char, ["a\0b"], &["--preview", "printf \"{}\" | hexdump -C"], {
    @snap;
});

insta_test!(preview_window_left, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "left"], {
    @snap;
});

insta_test!(preview_window_down, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "down"], {
    @snap;
});

insta_test!(preview_window_up, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "up"], {
    @snap;
});

insta_test!(preview_offset_fixed, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "left:+123"], {
    @snap;
});

insta_test!(preview_offset_expr, ["123 321"], &["--preview", PREVIEW, "--preview-window", "left:+{2}"], {
    @snap;
});

insta_test!(preview_offset_fixed_and_expr, ["123 321"], &["--preview", PREVIEW, "--preview-window", "left:+{2}-2"], {
    @snap;
});

insta_test!(preview_nowrap, ["x"], &["--preview", "echo a bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "--preview-window", "up"], {
    @snap;
});

insta_test!(preview_wrap, ["x"], &["--preview", "echo a      bbbbbbbb", "--preview-window", "left:10:wrap"], {
    @snap;
});

// Test that preview updates when navigating between items
insta_test!(preview_navigation, ["a", "b", "c"], &["--preview", &common::echo_command("{}")], {
    @snap;
    @key Up;
    @snap;
});

#[cfg(unix)]
insta_test!(
    preview_env_vars,
    ["aaa", "bbb"],
    &[
        "--preview",
        "echo Q=$SKIM_QUERY FQ=$FZF_QUERY C=$SKIM_CURRENT_ITEM M=$SKIM_MATCH_COUNT S=$SKIM_SELECT_COUNT D=$SKIM_DIRECTION IS=$SKIM_INPUT_STATE P=$SKIM_PROMPT PT=$SKIM_POINTER W=$SKIM_WRAP N=$SKIM_NTH A=$SKIM_ACTION K=$SKIM_KEY T=$SKIM_PREVIEW_TOP L=$SKIM_PREVIEW_LEFT PL=$SKIM_PREVIEW_LINES PC=$SKIM_PREVIEW_COLUMNS",
        "--preview-window",
        "up:wrap",
        "--wrap",
        "--nth",
        "1"
    ],
    {
        @snap;
        @type "bbb";
        @snap;
    }
);

insta_test!(preview_plus, ["a", "b", "c"], &["--preview", &common::echo_command("{+}"), "-m"], {

    @snap;
    @key Up;
    @snap;
    @shift Tab;
    @snap;
    @shift Tab;
    @snap;
    @action DeselectAll;
    @snap;
});

insta_test!(preview_matched_items, ["ab", "a", "b"], &["--no-sort", "--preview", &common::echo_command("matches={*:-}")], {
    @snap;
    @char 'a';
    @snap;
    @char 'b';
    @snap;
    @char 'z';
    @snap;
});

#[cfg(unix)]
insta_test!(preview_keeps_braces, ["a", "b"], &["--preview", "[ -n {} ] && { echo X{}X; }"], {
    @snap;
});

#[cfg(feature = "image")]
insta_test!(preview_image_lenna, ["examples/Lenna.png"], &["--preview", "{}", "--image", "halfblocks"], {
    @snap;
});

#[cfg(feature = "image")]
insta_test!(preview_image_missing, ["examples/missing.png"], &["--preview", "{}", "--image", "halfblocks"], {
    @snap;
});

#[cfg(feature = "image")]
insta_test!(preview_image_navigation, ["examples/missing.png", "examples/Lenna.png"], &["--preview", "{}", "--image", "halfblocks"], {
    @snap;
    @key Up;
    @snap;
});

#[cfg(feature = "image")]
insta_test!(preview_image_window_down, ["examples/Lenna.png"], &["--preview", "{}", "--image", "halfblocks", "--preview-window", "down:40%"], {
    @snap;
});

insta_test!(
    preview_window_right_neg,
    ["a", "b", "c"],
    &["--preview", PREVIEW, "--preview-window", "right:-10"]
);
insta_test!(
    preview_window_left_neg,
    ["a", "b", "c"],
    &["--preview", PREVIEW, "--preview-window", "left:-10"]
);
insta_test!(
    preview_window_up_neg,
    ["a", "b", "c"],
    &["--preview", PREVIEW, "--preview-window", "up:-10"]
);
insta_test!(
    preview_window_down_neg,
    ["a", "b", "c"],
    &["--preview", PREVIEW, "--preview-window", "down:-10"]
);

#[cfg(target_os = "linux")]
insta_test!(preview_no_pty_linux, ["x"], &["--preview", "tty -s && echo YES || echo NO", "--preview-window", "wrap"], {
    @snap;
});

#[cfg(target_os = "linux")]
mod preview_pty {
    use super::PREVIEW;

    insta_test!(preview_pty_flag, ["x"], &["--preview", "tty -s && echo YES || echo NO", "--preview-window", ":pty"], {
        @snap;
    });
    insta_test!(preview_pty_preserve_quotes, ["'\"ABC\"'"], &["--preview", "echo X{}X", "--preview-window", ":pty"], {
        @snap;
    });

    insta_test!(preview_pty_nul_char, ["a\0b"], &["--preview", "printf \"{}\" | hexdump -C", "--preview-window", ":pty"], {
        @snap;
    });

    insta_test!(preview_pty_window_left, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "left:pty"], {
        @snap;
    });

    insta_test!(preview_pty_window_down, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "down:pty"], {
        @snap;
    });

    insta_test!(preview_pty_window_up, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "up:pty"], {
        @snap;
    });

    insta_test!(preview_pty_offset_fixed, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "left:+123:pty"], {
        @snap;
    });

    insta_test!(preview_pty_offset_expr, ["123 321"], &["--preview", PREVIEW, "--preview-window", "left:+{2}:pty"], {
        @snap;
    });

    insta_test!(preview_pty_offset_fixed_and_expr, ["123 321"], &["--preview", PREVIEW, "--preview-window", "left:+{2}-2:pty"], {
        @snap;
    });

    insta_test!(preview_pty_nowrap, ["x"], &["--preview", "echo a bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "--preview-window", "up:pty"], {
        @snap;
    });

    insta_test!(preview_pty_wrap, ["x"], &["--preview", "echo a      bbbbbbbbbb", "--preview-window", "left:10:pty:wrap"], {
        @snap;
    });

    // Test that preview updates when navigating between items
    insta_test!(preview_pty_navigation, ["a", "b", "c"], &["--preview", "echo {}", "--preview-window", ":pty"], {
        @snap;
        @key Up;
        @snap;
    });

    insta_test!(preview_pty_plus, ["a", "b", "c"], &["--preview", "echo {+}", "-m", "--preview-window", ":pty"], {
        @snap;
        @key Up;
        @snap;
        @shift Tab;
        @snap;
        @shift Tab;
        @snap;
        @action DeselectAll;
        @snap;
    });
}

insta_test!(preview_label, ["a", "b"], &["--preview", PREVIEW, "--preview-window", "down", "--preview-label", "my label"], {
    @snap;
});
