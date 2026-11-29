#![allow(missing_docs, clippy::pedantic)]

#[allow(dead_code)]
#[macro_use]
mod common;

// Matched query characters get the `current_match` color (1) on the selected row
// and `matched` (9) elsewhere. `@snap_color` captures the per-cell styling so the
// highlight is actually asserted, cross-platform.
insta_test!(highlight_match, ["apple", "banana", "grape"], &["--color=matched:9,current_match:1"], {
    @type "pp";
    @snap;
    @snap_color;
});

// With `current_bg:236`, the selected row also carries that background while its
// matched characters keep the `current_match` foreground (1).
insta_test!(highlight_split_match, ["apple", "banana", "grape"], &["--color=matched:9,current_match:1,current_bg:236"], {
    @type "aaa";
    @snap;
    @snap_color;
});

// Each space-separated query term gets the next color of the `hl` / `hl+` lists
// (`/`-separated): `rs` uses 1 (4 on the current line) and `tui` 2 (5).
insta_test!(highlight_per_term_colors, ["src/tui/app.rs", "src/lib.rs", "tests/tui.rs"], &["--color=hl:1/2/3,hl+:4/5/6"], {
    @type "rs tui";
    @snap;
    @snap_color;
});

// With more terms than colors, the colors cycle: the third term reuses the first color.
// `hl+` has a single entry, so the current line keeps its fg for the first term and
// takes the `hl` colors for the others.
insta_test!(highlight_per_term_colors_cycle, ["alpha beta gamma"], &["--color=hl:1/2,hl+:4:bold"], {
    @type "alp bet gam";
    @snap_color;
});

// Per-term colors also apply on top of ANSI-colored items (the second, non-current one).
insta_test!(highlight_per_term_colors_ansi, @cmd "printf 'foo bar\\n\\033[33mfoo\\033[0m bar\\n'", &["--ansi", "--color=hl:1/2"], {
    @type "foo bar";
    @snap_color;
});
