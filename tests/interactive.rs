#![allow(missing_docs, clippy::pedantic)]
// Pure Zellij-harness e2e tests: they drive `sk` entirely through the terminal
// and depend on nothing OS-specific beyond the harness itself, which is
// cross-platform (see tests/common/zellij.rs). So these run on Linux, macOS and
// Windows.
#[allow(dead_code)]
#[macro_use]
mod common;
use std::io::Cursor;

use skim::prelude::*;

use common::zellij::Keys;
use common::zellij::Keys::*;

sk_test!(sk_version_long, "", &["--version"], {
  @output[0] starts_with("sk ");
});
sk_test!(sk_version_short, "", &["-V"], {
  @output[0] starts_with("sk ");
});

fn assert_no_clear_preserves_rows(
    layout: &str,
    height: &str,
    near_bottom: bool,
    exit_key: Keys<'_>,
) -> std::io::Result<()> {
    let expected = [
        "retained-a",
        "retained-b",
        "retained-c",
        "retained-header",
        "retained-prompt>",
    ];
    let zellij = common::zellij::ZellijController::new_named("noclearrows")?;
    if near_bottom {
        zellij.send_keys(&[Str("printf '\\n%.0s' {1..22}"), Enter])?;
        zellij.until(|lines| lines.first().is_some_and(|line| line.trim() == "skim$"))?;
    }
    // Leave top rows for scrolling when a fullscreen layout puts the prompt at the top.
    let margin = if height == "100%" && layout != "default" {
        "--margin=3,0"
    } else {
        ""
    };
    let command = format!(
        "printf 'retained-%s\\n' a b c | {}{} --no-clear --height={height} {margin} --layout={layout} --info=hidden --header=retained-''header --prompt='retained-''prompt>'",
        common::SKIM_SHELL_ENV_CLEAR,
        common::sk_sh()
    );
    // The echoed command must not contain any rendered label.
    assert!(expected.iter().all(|label| !command.contains(label)));
    zellij.send_keys(&[Str(&command), Enter])?;
    // ConPTY can put the header and prompt on the same captured row.
    zellij.until(|lines| {
        expected
            .iter()
            .all(|expected| lines.iter().any(|line| line.contains(expected)))
    })?;
    let before = zellij.capture()?;
    let retained: Vec<_> = before
        .iter()
        .filter(|line| expected.iter().any(|expected| line.contains(expected)))
        .map(|line| line.trim().to_string())
        .collect();
    zellij.send_keys(&[exit_key])?;
    zellij.until(|lines| {
        lines.first().is_some_and(|line| line.trim() == "skim$")
            && retained.iter().all(|kept| lines.iter().any(|line| line.trim() == kept))
    })
}

macro_rules! no_clear_cases {
    ($($name:ident: ($layout:literal, $height:literal, $near_bottom:literal, $key:ident)),+ $(,)?) => {
        $(
            #[test]
            fn $name() -> std::io::Result<()> {
                assert_no_clear_preserves_rows($layout, $height, $near_bottom, $key)
            }
        )+
    };
}

no_clear_cases! {
    no_clear_default_fullscreen_enter: ("default", "100%", false, Enter),
    no_clear_default_fullscreen_escape: ("default", "100%", false, Escape),
    no_clear_default_inline_enter: ("default", "10%", false, Enter),
    no_clear_default_inline_escape: ("default", "10%", false, Escape),
    no_clear_default_inline_bottom_enter: ("default", "10%", true, Enter),
    no_clear_default_inline_bottom_escape: ("default", "10%", true, Escape),
    no_clear_reverse_fullscreen_enter: ("reverse", "100%", false, Enter),
    no_clear_reverse_fullscreen_escape: ("reverse", "100%", false, Escape),
    no_clear_reverse_inline_enter: ("reverse", "10%", false, Enter),
    no_clear_reverse_inline_escape: ("reverse", "10%", false, Escape),
    no_clear_reverse_inline_bottom_enter: ("reverse", "10%", true, Enter),
    no_clear_reverse_inline_bottom_escape: ("reverse", "10%", true, Escape),
    no_clear_reverse_list_fullscreen_enter: ("reverse-list", "100%", false, Enter),
    no_clear_reverse_list_fullscreen_escape: ("reverse-list", "100%", false, Escape),
    no_clear_reverse_list_inline_enter: ("reverse-list", "10%", false, Enter),
    no_clear_reverse_list_inline_escape: ("reverse-list", "10%", false, Escape),
    no_clear_reverse_list_inline_bottom_enter: ("reverse-list", "10%", true, Enter),
    no_clear_reverse_list_inline_bottom_escape: ("reverse-list", "10%", true, Escape),
}

sk_test!(inline_clear_on_exit, @cmd "seq 1 10", &["--height=50%"], {
    @capture[0] starts_with(">");
    @keys Escape;
    @lines |l| (!l.iter().any(|line| line.starts_with(">")));
});

sk_test!(inline_clear_on_exit_reverse, @cmd "seq 1 10", &["--height=50%", "--layout=reverse"], {
    @capture[*] starts_with(">");
    @keys Escape;
    @lines |l| (!l.iter().any(|line| line.starts_with(">")));
});

sk_test!(inline_clear_on_exit_reverse_list, @cmd "seq 1 10", &["--height=50%", "--layout=reverse-list"], {
    @capture[*] starts_with(">");
    @keys Escape;
    @lines |l| (!l.iter().any(|line| line.starts_with(">")));
});

sk_test!(issue_1120_height_mode_clears_on_exit, @cmd "seq 1 10", &["--height=50%"], {
    @capture[0] starts_with(">");
    @keys Key('\x1b');
    @lines |l| (!l.iter().any(|line| line.starts_with(">")));
});

sk_test!(min_height_grows_inline_viewport, @cmd "for i in {1..20}; do echo min-height-item-$i; done", &["--height=20%", "--min-height=10"], {
    @lines |l| (l.iter().map(|line| line.matches("min-height-item-").count()).sum::<usize>() >= 7);
    @keys Escape;
});

sk_test!(result_query_change_cancels_stale_one_binding, "item\\nother-a\\nother-b", &[
    "--sync", "--query=item", "--no-sort", "--bind='result:unbind(result)+set-query(other),one:accept'",
], {
    @lines |l| (l.iter().any(|line| line.trim_end().ends_with("> other")) && l.iter().any(|line| line.contains("other-b")));
    @keys Enter;
    @output[0] starts_with("other-a");
});

#[test]
fn toggle_zoom_switches_between_height_area_and_full_screen() -> std::io::Result<()> {
    let zellij = common::zellij::ZellijController::new_named("togglezoom")?;
    let is_item = |line: &String, n: u32| line.trim() == n.to_string() || line.trim() == format!("> {n}");
    zellij.send_keys(&[Str("echo zoom-''marker"), Enter])?;
    zellij.until(|lines| lines.iter().any(|line| line.trim() == "zoom-marker"))?;
    let command = format!(
        "seq 1 100 | {}{} --height=6 --info=hidden",
        common::SKIM_SHELL_ENV_CLEAR,
        common::sk_sh()
    );
    zellij.send_keys(&[Str(&command), Enter])?;
    zellij.until(|lines| lines.iter().any(|line| is_item(line, 3)) && !lines.iter().any(|line| is_item(line, 12)))?;

    zellij.send_keys(&[Alt(&Key('z'))])?;
    zellij.until(|lines| {
        lines.iter().any(|line| is_item(line, 12)) && !lines.iter().any(|line| line.trim() == "zoom-marker")
    })?;

    zellij.send_keys(&[Alt(&Key('z'))])?;
    zellij.until(|lines| {
        lines.iter().any(|line| line.trim() == "zoom-marker")
            && lines.iter().any(|line| is_item(line, 3))
            && !lines.iter().any(|line| is_item(line, 12))
    })?;

    zellij.send_keys(&[Alt(&Key('z'))])?;
    zellij.until(|lines| lines.iter().any(|line| is_item(line, 12)))?;
    zellij.send_keys(&[Escape])?;
    zellij.until(|lines| {
        lines.iter().any(|line| line.trim() == "zoom-marker")
            && !lines.iter().any(|line| is_item(line, 3) || is_item(line, 12))
    })
}

#[cfg(unix)]
#[test]
fn zoom_restarts_preview_with_new_dimensions() -> std::io::Result<()> {
    let zellij = common::zellij::ZellijController::new_named("zoompreview")?;
    let command = format!(
        "echo a | {}{} --height=6 --min-height=6 --bind=ctrl-g:toggle-zoom --preview 'echo size-$SKIM_PREVIEW_LINES' --preview-window=right:50%",
        common::SKIM_SHELL_ENV_CLEAR,
        common::sk_sh()
    );
    zellij.send_keys(&[Str(&command), Enter])?;
    zellij.until(|lines| lines.iter().any(|line| line.contains("size-6")))?;
    zellij.send_keys(&[Ctrl(&Key('g'))])?;
    zellij.until(|lines| {
        lines.iter().any(|line| {
            line.trim_end()
                .split_once("size-")
                .and_then(|(_, rows)| rows.parse::<u16>().ok())
                .is_some_and(|rows| rows > 6)
        })
    })?;
    zellij.send_keys(&[Ctrl(&Key('g'))])?;
    zellij.until(|lines| lines.iter().any(|line| line.contains("size-6")))?;
    zellij.send_keys(&[Escape])
}

#[test]
fn accepting_while_zoomed_retains_the_final_inline_frame() -> std::io::Result<()> {
    let zellij = common::zellij::ZellijController::new_named("zoomnoclear")?;
    let command = format!(
        "printf '%s\\n' a b | {}{} --height=6 --no-clear --info=hidden --prompt='zoom-''query> '",
        common::SKIM_SHELL_ENV_CLEAR,
        common::sk_sh()
    );
    zellij.send_keys(&[Str(&command), Enter])?;
    zellij.until(|lines| lines.iter().any(|line| line.trim() == "> a"))?;
    zellij.send_keys(&[Alt(&Key('z')), Key('b')])?;
    zellij.until(|lines| lines.iter().any(|line| line.contains("zoom-query> b")))?;
    zellij.send_keys(&[Enter])?;
    zellij.until(|lines| {
        lines.first().is_some_and(|line| line.trim() == "skim$")
            && lines.iter().any(|line| line.contains("zoom-query> b"))
    })
}

#[test]
fn library_builder_min_height_child() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("SKIM_MIN_HEIGHT_BUILDER_CHILD").is_none() {
        return Ok(());
    }

    let options = SkimOptionsBuilder::default().height("20%").min_height("10").build()?;
    let items = SkimItemReader::default().of_bufread(Cursor::new(
        (1..=20)
            .map(|i| format!("builder-min-height-item-{i}"))
            .collect::<Vec<_>>()
            .join("\n"),
    ));
    Skim::run_with(options, Some(items))?;
    Ok(())
}

#[test]
fn library_builder_min_height_resizes_and_scrolls() -> Result<(), Box<dyn std::error::Error>> {
    let zellij = common::zellij::ZellijController::new_named("builderminheight")?;
    zellij.send_keys(&[Str("printf '\\n%.0s' {1..22}"), Enter])?;
    zellij.until(|lines| lines.first().is_some_and(|line| line.starts_with("skim$")))?;

    let test_binary = std::env::current_exe()?.to_string_lossy().replace('\\', "/");
    let test_binary = format!("'{}'", test_binary.replace('\'', "'\\''"));
    let command =
        format!("SKIM_MIN_HEIGHT_BUILDER_CHILD=1 {test_binary} --exact library_builder_min_height_child --nocapture");
    zellij.send_keys(&[Str(&command), Enter])?;
    zellij.until(|lines| {
        lines
            .iter()
            .map(|line| line.matches("builder-min-height-item-").count())
            .sum::<usize>()
            >= 7
    })?;
    zellij.send_keys(&[Escape])?;
    zellij.until(|lines| lines.iter().any(|line| line.contains("test result: ok")))?;
    Ok(())
}

#[test]
fn min_height_scrolls_when_cursor_is_near_terminal_bottom() -> std::io::Result<()> {
    let mut zellij = common::zellij::ZellijController::new_named("minheightscroll")?;
    zellij.send_keys(&[Str("printf '\\n%.0s' {1..22}"), Enter])?;
    zellij.until(|lines| lines.first().is_some_and(|line| line.starts_with("skim$")))?;

    zellij.start_sk(
        Some("for i in {1..20}; do echo min-height-scroll-item-$i; done"),
        &["--height=20%", "--min-height=10"],
    )?;
    zellij.until(|lines| {
        lines
            .iter()
            .map(|line| line.matches("min-height-scroll-item-").count())
            .sum::<usize>()
            >= 7
    })?;
    zellij.send_keys(&[Escape])?;
    Ok(())
}
