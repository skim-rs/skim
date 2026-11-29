use super::*;

#[test]
fn separator_style_is_independent_in_all_palettes() {
    for palette in [
        "none",
        "bw",
        "16",
        "dark",
        "light",
        "molokai",
        "catppuccin-mocha",
        "catppuccin-macchiato",
        "catppuccin-latte",
        "catppuccin-frappe",
    ] {
        let base = ColorTheme::from_options(palette);
        assert!(base.separator.add_modifier.contains(Modifier::DIM));
        let custom = ColorTheme::from_options(&format!("{palette},separator:#666666:bold"));
        assert_eq!(custom.separator.fg, Some(Color::Rgb(102, 102, 102)));
        assert!(custom.separator.add_modifier.contains(Modifier::BOLD));
        assert_eq!(custom.border, base.border);
        assert_eq!(custom.header, base.header);
        assert_eq!(custom.info, base.info);
    }
}

#[test]
fn test_base_themes() {
    // Test that base themes have expected properties
    let none = ColorTheme::none();
    // Spinner should be bold even in none theme
    assert!(none.spinner.add_modifier.contains(Modifier::BOLD));

    let bw = ColorTheme::bw();
    assert!(bw.matched().add_modifier.contains(Modifier::UNDERLINED));
    assert!(bw.current.add_modifier.contains(Modifier::REVERSED));

    let theme_16 = ColorTheme::default16();
    assert_eq!(theme_16.matched().fg, Some(Color::Green));
    assert_eq!(theme_16.matched().bg, None);

    let dark = ColorTheme::dark256();
    assert_eq!(dark.matched().fg, Some(Color::Indexed(108)));
    assert_eq!(dark.matched().bg, Some(Color::Indexed(0)));

    let molokai = ColorTheme::molokai256();
    assert_eq!(molokai.matched().fg, Some(Color::Indexed(234)));
    assert_eq!(molokai.matched().bg, Some(Color::Indexed(186)));

    let light = ColorTheme::light256();
    assert_eq!(light.matched().fg, Some(Color::Indexed(0)));
    assert_eq!(light.matched().bg, Some(Color::Indexed(220)));

    // The scrollbar thumb defaults to the theme's border color, so it reads as
    // uniform chrome instead of inheriting the current-line highlight.
    assert_eq!(dark.scrollbar.fg, Some(Color::Indexed(59)));
    assert_eq!(light.scrollbar.fg, Some(Color::Indexed(145)));
    // The colorless theme leaves it unset (NO_COLOR renders no thumb style).
    assert_eq!(none.scrollbar.fg, None);
}

#[test]
fn test_from_options_base_themes() {
    // Test base theme names
    let dark = ColorTheme::from_options("dark");
    assert!(dark.matched().fg.is_some());

    let molokai = ColorTheme::from_options("molokai");
    assert!(molokai.matched().fg.is_some());

    let light = ColorTheme::from_options("light");
    assert!(light.matched().fg.is_some());

    let theme_16 = ColorTheme::from_options("16");
    assert!(theme_16.matched().fg.is_some());

    let bw = ColorTheme::from_options("bw");
    assert!(bw.matched().add_modifier.contains(Modifier::UNDERLINED));

    // Test that "none" theme uses reset style (which may have default colors from terminal)
    let none = ColorTheme::from_options("none");
    // Spinner should still be bold even in none theme
    assert!(none.spinner.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn test_ansi_color_parsing() {
    // Test ANSI color (0-255)
    let theme = ColorTheme::from_options("matched:108");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));

    let theme = ColorTheme::from_options("prompt:25");
    assert_eq!(theme.prompt.fg, Some(Color::Indexed(25)));

    // The scrollbar thumb is themeable via the `scrollbar` color key.
    let theme = ColorTheme::from_options("scrollbar:240");
    assert_eq!(theme.scrollbar.fg, Some(Color::Indexed(240)));
}

#[test]
fn test_rgb_hex_color_parsing() {
    // Test RGB hex color (#rrggbb)
    let theme = ColorTheme::from_options("matched:#ff0000");
    assert_eq!(theme.matched().fg, Some(Color::Rgb(255, 0, 0)));

    let theme = ColorTheme::from_options("prompt:#00ff00");
    assert_eq!(theme.prompt.fg, Some(Color::Rgb(0, 255, 0)));

    let theme = ColorTheme::from_options("info:#0000ff");
    assert_eq!(theme.info.fg, Some(Color::Rgb(0, 0, 255)));
}

#[test]
fn test_color_with_modifiers() {
    // Test color with bold modifier
    let theme = ColorTheme::from_options("matched:108:bold");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));
    assert!(theme.matched().add_modifier.contains(Modifier::BOLD));

    // Test color with underline modifier
    let theme = ColorTheme::from_options("matched:108:underlined");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));
    assert!(theme.matched().add_modifier.contains(Modifier::UNDERLINED));

    // Test color with multiple modifiers (using +)
    let theme = ColorTheme::from_options("matched:108:bold:underlined");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));
    assert!(theme.matched().add_modifier.contains(Modifier::BOLD));
    assert!(theme.matched().add_modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn test_modifier_shortcuts() {
    // Test short modifier names
    let theme = ColorTheme::from_options("matched:108:b");
    assert!(theme.matched().add_modifier.contains(Modifier::BOLD));

    let theme = ColorTheme::from_options("matched:108:u");
    assert!(theme.matched().add_modifier.contains(Modifier::UNDERLINED));

    let theme = ColorTheme::from_options("matched:108:i");
    assert!(theme.matched().add_modifier.contains(Modifier::ITALIC));

    let theme = ColorTheme::from_options("matched:108:r");
    assert!(theme.matched().add_modifier.contains(Modifier::REVERSED));

    let theme = ColorTheme::from_options("matched:108:d");
    assert!(theme.matched().add_modifier.contains(Modifier::DIM));

    let theme = ColorTheme::from_options("matched:108:c");
    assert!(theme.matched().add_modifier.contains(Modifier::CROSSED_OUT));
}

#[test]
fn test_regular_modifier_reset() {
    // Test that 'regular' or 'x' resets modifiers
    let theme = ColorTheme::from_options("matched:108:x:bold");
    assert!(theme.matched().add_modifier.contains(Modifier::BOLD));
    assert!(!theme.matched().add_modifier.contains(Modifier::ITALIC));

    let theme = ColorTheme::from_options("matched:108:regular:underlined");
    assert!(theme.matched().add_modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn test_multiple_color_components() {
    // Test multiple color components separated by comma
    let theme = ColorTheme::from_options("matched:108,prompt:25");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));
    assert_eq!(theme.prompt.fg, Some(Color::Indexed(25)));

    let theme = ColorTheme::from_options("matched:#ff0000:bold,prompt:#00ff00:underlined");
    assert_eq!(theme.matched().fg, Some(Color::Rgb(255, 0, 0)));
    assert!(theme.matched().add_modifier.contains(Modifier::BOLD));
    assert_eq!(theme.prompt.fg, Some(Color::Rgb(0, 255, 0)));
    assert!(theme.prompt.add_modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn test_component_name_aliases() {
    // Test that aliases work correctly
    let theme = ColorTheme::from_options("hl:108");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));

    let theme = ColorTheme::from_options("fg+:254");
    assert_eq!(theme.current.fg, Some(Color::Indexed(254)));

    let theme = ColorTheme::from_options("bg+:236");
    assert_eq!(theme.current.bg, Some(Color::Indexed(236)));

    let theme = ColorTheme::from_options("hl+:151");
    // hl+ is an alias for current_match
    assert_eq!(theme.current_match().fg, Some(Color::Indexed(151)));

    let theme = ColorTheme::from_options("pointer:161");
    assert_eq!(theme.cursor.fg, Some(Color::Indexed(161)));

    let theme = ColorTheme::from_options("marker:168");
    assert_eq!(theme.selected.fg, Some(Color::Indexed(168)));
}

#[test]
fn test_background_color() {
    // Test setting background color explicitly
    let theme = ColorTheme::from_options("matched_bg:0");
    assert_eq!(theme.matched().bg, Some(Color::Indexed(0)));

    let theme = ColorTheme::from_options("matched-bg:236");
    assert_eq!(theme.matched().bg, Some(Color::Indexed(236)));
}

#[test]
fn test_default_theme_with_overrides() {
    // Test overriding default theme
    let theme = ColorTheme::from_options("default,matched:200");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(200)));
    // Other colors should still be from default theme
    assert!(theme.prompt.fg.is_some());
}

#[test]
fn test_theme_with_overrides() {
    // Test overriding theme
    for opts in &["16,prompt:200", "prompt:150,16,prompt:200"] {
        let theme = ColorTheme::from_options(opts);
        assert_eq!(theme.prompt.fg, Some(Color::Indexed(200)));
        // Other colors should still be from given theme
        assert_eq!(theme.matched().fg, Some(Color::Green));
        assert_eq!(theme.matched().bg, None);
    }
}

#[test]
fn test_all_component_names() {
    // Test all valid component names with their specific colors
    let theme = ColorTheme::from_options("normal:108");
    assert_eq!(theme.normal.fg, Some(Color::Indexed(108)));

    let theme = ColorTheme::from_options("matched:109");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(109)));

    let theme = ColorTheme::from_options("current:110");
    assert_eq!(theme.current.fg, Some(Color::Indexed(110)));

    let theme = ColorTheme::from_options("current_match:111");
    // current_match should now correctly set current_match.fg
    assert_eq!(theme.current_match().fg, Some(Color::Indexed(111)));

    let theme = ColorTheme::from_options("query:112");
    assert_eq!(theme.query.fg, Some(Color::Indexed(112)));

    let theme = ColorTheme::from_options("spinner:113");
    assert_eq!(theme.spinner.fg, Some(Color::Indexed(113)));

    let theme = ColorTheme::from_options("info:114");
    assert_eq!(theme.info.fg, Some(Color::Indexed(114)));

    let theme = ColorTheme::from_options("prompt:115");
    assert_eq!(theme.prompt.fg, Some(Color::Indexed(115)));

    let theme = ColorTheme::from_options("cursor:116");
    assert_eq!(theme.cursor.fg, Some(Color::Indexed(116)));

    let theme = ColorTheme::from_options("selected:117");
    assert_eq!(theme.selected.fg, Some(Color::Indexed(117)));

    let theme = ColorTheme::from_options("header:118");
    assert_eq!(theme.header.fg, Some(Color::Indexed(118)));

    let theme = ColorTheme::from_options("border:119");
    assert_eq!(theme.border.fg, Some(Color::Indexed(119)));

    let theme = ColorTheme::from_options("scrollbar:120");
    assert_eq!(theme.scrollbar.fg, Some(Color::Indexed(120)));
}

#[test]
fn test_invalid_color_graceful_handling() {
    // Test that invalid color values don't crash
    // When color is invalid (not a number), it returns None and the color isn't set
    // So the theme starts with dark256() and the invalid color spec doesn't change it
    let theme = ColorTheme::from_options("matched:invalid");
    // Should remain the dark256 default since invalid color is ignored
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));
    assert_eq!(theme.matched().bg, Some(Color::Indexed(0)));

    // Invalid hex digits in #rrggbb format will use unwrap_or(255) fallback
    // So "#gggggg" becomes Rgb(255, 255, 255) since 'gg' is invalid hex
    let theme = ColorTheme::from_options("matched:#gggggg");
    assert_eq!(theme.matched().fg, Some(Color::Rgb(255, 255, 255)));
    // But the background remains from dark256 theme since we only set fg
    assert_eq!(theme.matched().bg, Some(Color::Indexed(0)));
}

#[test]
fn test_init_from_options() {
    // Test initialization from SkimOptions
    let opts = crate::options::SkimOptionsBuilder::default()
        .color("matched:108")
        .build()
        .unwrap();
    let theme = ColorTheme::init_from_options(&opts);
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));
}

#[test]
fn test_complex_color_spec() {
    // Test a complex real-world color specification
    let theme = ColorTheme::from_options("dark,matched:#00ff00:bold,prompt:#0000ff:underlined,current:#ffff00:italic");
    assert_eq!(theme.matched().fg, Some(Color::Rgb(0, 255, 0)));
    assert!(theme.matched().add_modifier.contains(Modifier::BOLD));
    assert_eq!(theme.prompt.fg, Some(Color::Rgb(0, 0, 255)));
    assert!(theme.prompt.add_modifier.contains(Modifier::UNDERLINED));
    assert_eq!(theme.current.fg, Some(Color::Rgb(255, 255, 0)));
    assert!(theme.current.add_modifier.contains(Modifier::ITALIC));
}

#[test]
fn test_minus_one_color_reset() {
    // `hl:-1:reverse` should not have foreground or background color, but keep the reverse modifier
    let theme = ColorTheme::from_options("dark,hl:-1:reverse,hl-bg:-1,hl+:-1:bold,bg+:-1");
    assert_eq!(theme.matched().fg, Some(Color::Reset));
    assert_eq!(theme.matched().bg, Some(Color::Reset));
    assert!(theme.matched().add_modifier.contains(Modifier::REVERSED));
    assert_eq!(theme.current_match().fg, Some(Color::Reset));
    assert_ne!(theme.current_match().bg, Some(Color::Reset));
    assert!(theme.current_match().add_modifier.contains(Modifier::BOLD));
    let theme = ColorTheme::from_options("dark,prompt:-1:underlined");
    assert_eq!(theme.prompt.fg, Some(Color::Reset));
    assert!(theme.prompt.add_modifier.contains(Modifier::UNDERLINED));
    let theme = ColorTheme::from_options("dark,bg+:-1");
    assert_eq!(theme.current.bg, Some(Color::Reset));
}

#[test]
fn test_catppuccin_themes_have_colors() {
    for theme in [
        ColorTheme::catppuccin_mocha(),
        ColorTheme::catppuccin_macchiato(),
        ColorTheme::catppuccin_latte(),
        ColorTheme::catppuccin_frappe(),
    ] {
        assert!(theme.matched().fg.is_some());
        assert!(theme.current.bg.is_some());
    }
}

#[test]
fn test_from_options_catppuccin_aliases() {
    // Both underscore and hyphen spellings must resolve to a populated theme.
    for name in [
        "catppuccin_mocha",
        "catppuccin-mocha",
        "catppuccin_macchiato",
        "catppuccin-macchiato",
        "catppuccin_latte",
        "catppuccin-latte",
        "catppuccin_frappe",
        "catppuccin-frappe",
    ] {
        let theme = ColorTheme::from_options(name);
        assert!(theme.matched().fg.is_some(), "theme {name} should have a matched fg");
    }
}

#[test]
fn test_from_options_default_and_empty_aliases() {
    let default = ColorTheme::from_options("default");
    assert_eq!(default.matched().fg, ColorTheme::dark256().matched().fg);

    let empty = ColorTheme::from_options("empty");
    assert!(empty.spinner.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn test_from_options_unknown_falls_back_to_dark() {
    let unknown = ColorTheme::from_options("this-is-not-a-real-theme");
    assert_eq!(unknown.matched().fg, ColorTheme::dark256().matched().fg);
}

#[test]
fn test_unknown_modifier_is_ignored() {
    // An unrecognised modifier name is dropped without affecting the color.
    let theme = ColorTheme::from_options("matched:108:notamodifier");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(108)));
}

#[test]
fn test_explicit_fg_layer_suffix() {
    let theme = ColorTheme::from_options("matched_fg:5");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(5)));
    let theme = ColorTheme::from_options("matched-fg:6");
    assert_eq!(theme.matched().fg, Some(Color::Indexed(6)));
}

#[test]
fn test_underline_layer_suffixes() {
    // `_u` / `-u` and the long `_underline` form set the underline color.
    let theme = ColorTheme::from_options("matched_u:5");
    assert_eq!(theme.matched().underline_color, Some(Color::Indexed(5)));
    let theme = ColorTheme::from_options("matched-u:6");
    assert_eq!(theme.matched().underline_color, Some(Color::Indexed(6)));
    let theme = ColorTheme::from_options("matched_underline:7");
    assert_eq!(theme.matched().underline_color, Some(Color::Indexed(7)));
    let theme = ColorTheme::from_options("matched-underline:8");
    assert_eq!(theme.matched().underline_color, Some(Color::Indexed(8)));
}

#[test]
fn test_bare_bg_sets_normal_background() {
    // A bare "bg" name targets the normal style's background.
    let theme = ColorTheme::from_options("bg:5");
    assert_eq!(theme.normal.bg, Some(Color::Indexed(5)));
}

#[test]
fn test_unknown_component_name_is_noop() {
    // An unknown component returns early, leaving the dark256 default intact.
    let theme = ColorTheme::from_options("not_a_component:5");
    assert_eq!(theme.matched().fg, ColorTheme::dark256().matched().fg);
}

struct EnvGuard {
    key: &'static str,
    prior: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let prior = std::env::var_os(key);
        // SAFETY: caller must hold a serial lock so no other thread reads this var.
        unsafe { std::env::set_var(key, value) };
        Self { key, prior }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        // SAFETY: same serial-lock guarantee as set().
        unsafe {
            match &self.prior {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }
}

#[test]
#[serial_test::serial]
fn test_init_from_options_respects_no_color() {
    let _guard = EnvGuard::set("NO_COLOR", "1");
    let opts = crate::options::SkimOptionsBuilder::default().build().unwrap();
    let theme = ColorTheme::init_from_options(&opts);
    // NO_COLOR yields the `none` theme, matching the bare none() palette.
    assert_eq!(theme.matched().fg, ColorTheme::none().matched().fg);
}

#[test]
#[serial_test::serial]
fn test_init_from_options_empty_no_color_uses_default() {
    let _guard = EnvGuard::set("NO_COLOR", "");
    let opts = crate::options::SkimOptionsBuilder::default().build().unwrap();
    let theme = ColorTheme::init_from_options(&opts);
    // An empty NO_COLOR is ignored, so the dark256 default applies.
    assert_eq!(theme.matched().fg, ColorTheme::dark256().matched().fg);
}

#[test]
fn matched_palette_from_slash_separated_list() {
    let theme = ColorTheme::from_options("dark,hl:1/2:bold/magenta");
    let fgs: Vec<_> = theme.matched.iter().map(|s| s.fg).collect();
    assert_eq!(
        fgs,
        vec![Some(Color::Indexed(1)), Some(Color::Indexed(2)), Some(Color::Magenta)]
    );
    // new entries start as copies of the theme's first entry (dark keeps its bg 0)
    assert!(theme.matched.iter().all(|s| s.bg == Some(Color::Indexed(0))));
    assert!(theme.matched[1].add_modifier.contains(Modifier::BOLD));
    assert!(!theme.matched[0].add_modifier.contains(Modifier::BOLD));
}

#[test]
fn single_spec_applies_to_every_palette_entry() {
    let theme = ColorTheme::from_options("hl:1/2/3,hl_bg:236");
    assert_eq!(theme.matched.len(), 3);
    assert!(theme.matched.iter().all(|s| s.bg == Some(Color::Indexed(236))));

    // A later `hl` replaces the whole palette, truncating it
    let theme = ColorTheme::from_options("hl:1/2/3,hl_bg:236,hl:9");
    assert_eq!(theme.matched.len(), 1);
    assert_eq!(theme.matched().fg, Some(Color::Indexed(9)));
    assert_eq!(theme.matched().bg, Some(Color::Indexed(236)));
    let theme = ColorTheme::from_options("hl:1/2/3,hl:4/5");
    let fgs: Vec<_> = theme.matched.iter().map(|s| s.fg).collect();
    assert_eq!(fgs, vec![Some(Color::Indexed(4)), Some(Color::Indexed(5))]);
}

#[test]
fn shorter_hl_list_replaces_a_theme_palette() {
    // catppuccin ships 3 entries: a 2-color override cycles over those 2 colors only
    let theme = ColorTheme::from_options("catppuccin-mocha,hl:1/2,hl+:3/4");
    for current in [false, true] {
        let styles = theme.matched_styles(current);
        assert_eq!(styles.len(), 2, "current: {current}");
        // the theme's underline is kept
        assert!(styles.iter().all(|s| s.add_modifier.contains(Modifier::UNDERLINED)));
    }
    let context = crate::DisplayContext {
        matched_styles: theme.matched_styles(false),
        ..Default::default()
    };
    assert_eq!(context.matched_style_for(2).fg, Some(Color::Indexed(1)));
}

#[test]
fn named_colors_are_parsed() {
    let theme = ColorTheme::from_options("hl:green,prompt:lightblue,info:darkgray");
    assert_eq!(theme.matched().fg, Some(Color::Green));
    assert_eq!(theme.prompt.fg, Some(Color::LightBlue));
    assert_eq!(theme.info.fg, Some(Color::DarkGray));

    let theme = ColorTheme::from_options("hl:magenta/lightmagenta/gray/white,hl+:nope");
    let fgs: Vec<_> = theme.matched.iter().map(|s| s.fg).collect();
    assert_eq!(
        fgs,
        vec![
            Some(Color::Magenta),
            Some(Color::LightMagenta),
            Some(Color::Gray),
            Some(Color::White)
        ]
    );
    // an unknown color leaves the style as is
    assert_eq!(theme.current_match(), ColorTheme::dark256().current_match());
}

#[test]
fn current_match_palette_is_padded_from_matched() {
    // hl+ has a single entry: entries 1 and 2 take hl+'s bg and modifiers, hl's fg
    let theme = ColorTheme::from_options("dark,hl:1/2/3,hl+:4:bold");
    let current = theme.matched_styles(true);
    assert_eq!(current.len(), 3);
    let fgs: Vec<_> = current.iter().map(|s| s.fg).collect();
    assert_eq!(
        fgs,
        vec![
            Some(Color::Indexed(4)),
            Some(Color::Indexed(2)),
            Some(Color::Indexed(3))
        ]
    );
    assert!(current.iter().all(|s| s.bg == Some(Color::Indexed(236))));
    assert!(current.iter().all(|s| s.add_modifier.contains(Modifier::BOLD)));
    assert_eq!(theme.matched_styles(false).len(), 3);

    // and the other way around
    let theme = ColorTheme::from_options("hl+:4/5");
    let fgs: Vec<_> = theme.matched_styles(false).iter().map(|s| s.fg).collect();
    assert_eq!(fgs, vec![Some(Color::Indexed(108)), Some(Color::Indexed(5))]);
}

#[test]
fn default_themes_have_a_single_matched_style() {
    for palette in ["none", "bw", "16", "dark", "light", "molokai"] {
        let theme = ColorTheme::from_options(palette);
        assert_eq!(theme.matched.len(), 1, "{palette}");
        assert_eq!(theme.current_match.len(), 1, "{palette}");
    }
}

#[test]
#[allow(clippy::unreadable_literal)] // hex codes as written in the catppuccin palettes
fn catppuccin_themes_have_three_matched_styles() {
    // (flavor, blue, red, green, mauve) from the official catppuccin palettes
    let flavors = [
        ("catppuccin-mocha", 0x89b4fa, 0xf38ba8, 0xa6e3a1, 0xcba6f7),
        ("catppuccin-macchiato", 0x8aadf4, 0xed8796, 0xa6da95, 0xc6a0f6),
        ("catppuccin-frappe", 0x8caaee, 0xe78284, 0xa6d189, 0xca9ee6),
        ("catppuccin-latte", 0x1e66f5, 0xd20f39, 0x40a02b, 0x8839ef),
    ];
    let rgb = |hex: u32| {
        let [_, r, g, b] = hex.to_be_bytes();
        Some(Color::Rgb(r, g, b))
    };
    for (flavor, blue, red, green, mauve) in flavors {
        let theme = ColorTheme::from_options(flavor);
        let fgs: Vec<_> = theme.matched.iter().map(|s| s.fg).collect();
        assert_eq!(fgs, vec![rgb(blue), rgb(green), rgb(mauve)], "{flavor}");
        let fgs: Vec<_> = theme.current_match.iter().map(|s| s.fg).collect();
        assert_eq!(fgs, vec![rgb(red), rgb(green), rgb(mauve)], "{flavor}");
        let all = theme.matched.iter().chain(theme.current_match.iter());
        assert!(
            all.clone().all(|s| s.add_modifier.contains(Modifier::UNDERLINED)),
            "{flavor}"
        );
    }
}

#[test]
fn singular_matched_accessors_touch_the_first_entry_only() {
    let mut theme = ColorTheme::from_options("hl:1/2,hl+:3/4");
    theme.set_matched(Style::default().fg(Color::Red));
    theme.set_current_match(Style::default().fg(Color::Blue));
    assert_eq!(theme.matched(), Style::default().fg(Color::Red));
    assert_eq!(theme.current_match(), Style::default().fg(Color::Blue));
    assert_eq!(theme.matched[1].fg, Some(Color::Indexed(2)));
    assert_eq!(theme.current_match[1].fg, Some(Color::Indexed(4)));

    // an empty list reads as the default style, and setting it adds the entry
    theme.matched = Arc::from([]);
    assert_eq!(theme.matched(), Style::default());
    theme.set_matched(Style::default().fg(Color::Red));
    assert_eq!(theme.matched.len(), 1);
}
