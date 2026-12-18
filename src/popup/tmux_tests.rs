use super::*;
use crate::options::SkimOptionsBuilder;

fn opts(tmux: &str) -> crate::SkimOptions {
    SkimOptionsBuilder::default()
        .popup(tmux)
        .build()
        .expect("valid options")
}

fn opts_with_border(tmux: &str, border: crate::tui::BorderType) -> crate::SkimOptions {
    SkimOptionsBuilder::default()
        .popup(tmux)
        .border(border)
        .build()
        .expect("valid options")
}

fn opts_with_name(popup: &str, label: &str) -> crate::SkimOptions {
    let mut opts = opts(popup);
    opts.popup_name = Some(label.to_string());
    opts
}

#[test]
fn border_variants_map_to_tmux_borders() {
    use crate::tui::BorderType;
    for (border, expected) in [
        (BorderType::ForceOff, "none"),
        (BorderType::None, "single"),
        (BorderType::Plain, "single"),
        (BorderType::Rounded, "rounded"),
        (BorderType::Thick, "heavy"),
        (BorderType::Double, "double"),
        (BorderType::LightDoubleDashed, "double"),
    ] {
        let popup = TmuxPopup::build(&opts_with_border("center", border));
        let a = args(&popup);
        assert_eq!(get_flag(&a, "-b"), Some(expected), "border {border:?}");
    }
}

fn args(popup: &TmuxPopup) -> Vec<String> {
    popup.cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
}

fn get_flag<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].as_str())
}

#[test]
fn center_default_size() {
    let popup = TmuxPopup::build(&opts("center"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-h"), Some("50%"));
    assert_eq!(get_flag(&a, "-w"), Some("50%"));
    assert_eq!(get_flag(&a, "-x"), Some("C"));
    assert_eq!(get_flag(&a, "-y"), Some("C"));
}

#[test]
fn center_no_direction_defaults_to_center() {
    // Bare "50%" with no direction keyword defaults to Center
    let popup = TmuxPopup::build(&opts("50%"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-x"), Some("C"));
    assert_eq!(get_flag(&a, "-y"), Some("C"));
}

#[test]
fn top_direction() {
    let popup = TmuxPopup::build(&opts("top,40%"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-h"), Some("40%"));
    assert_eq!(get_flag(&a, "-w"), Some("100%"));
    assert_eq!(get_flag(&a, "-x"), Some("C"));
    assert_eq!(get_flag(&a, "-y"), Some("0%"));
}

#[test]
fn bottom_direction() {
    let popup = TmuxPopup::build(&opts("bottom,30%"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-h"), Some("30%"));
    assert_eq!(get_flag(&a, "-w"), Some("100%"));
    assert_eq!(get_flag(&a, "-x"), Some("C"));
    assert_eq!(get_flag(&a, "-y"), Some("100%"));
}

#[test]
fn left_direction() {
    let popup = TmuxPopup::build(&opts("left,30%"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-h"), Some("100%"));
    assert_eq!(get_flag(&a, "-w"), Some("30%"));
    assert_eq!(get_flag(&a, "-x"), Some("0%"));
    assert_eq!(get_flag(&a, "-y"), Some("C"));
}

#[test]
fn right_direction() {
    let popup = TmuxPopup::build(&opts("right,30%"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-h"), Some("100%"));
    assert_eq!(get_flag(&a, "-w"), Some("30%"));
    assert_eq!(get_flag(&a, "-x"), Some("100%"));
    assert_eq!(get_flag(&a, "-y"), Some("C"));
}

#[test]
fn two_dimensional_size_center() {
    // "center,WIDTH,HEIGHT" — for Center/Left/Right: height=rhs, width=lhs
    let popup = TmuxPopup::build(&opts("center,60%,40%"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-w"), Some("60%"));
    assert_eq!(get_flag(&a, "-h"), Some("40%"));
}

#[test]
fn two_dimensional_size_top() {
    // "top,HEIGHT,WIDTH" — for Top/Bottom: height=lhs, width=rhs
    let popup = TmuxPopup::build(&opts("top,30%,80%"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-h"), Some("30%"));
    assert_eq!(get_flag(&a, "-w"), Some("80%"));
}

#[test]
fn add_env_appends_e_flag() {
    let mut popup = TmuxPopup::build(&opts("center"));
    popup.add_env("FOO", "bar");
    popup.add_env("BAR", "a;b;");
    let a = args(&popup);
    assert!(a.windows(2).any(|w| w == ["-e", "FOO=bar"]));
    assert!(a.windows(2).any(|w| w == ["-e", "BAR=a;b\\;"]));
}

#[test]
fn no_title_without_popup_name() {
    let popup = TmuxPopup::build(&opts("center"));
    let a = args(&popup);
    assert!(!a.iter().any(|arg| arg == "-T"));
}

#[test]
fn title_from_popup_name() {
    let popup = TmuxPopup::build(&opts_with_name("center", "Command history"));
    let a = args(&popup);
    assert_eq!(get_flag(&a, "-T"), Some("Command history"));
}

#[test]
fn escape_tmux_format_plain_unchanged() {
    assert_eq!(escape_tmux_format("skim"), "skim");
}

#[test]
fn escape_tmux_format_doubles_hash() {
    assert_eq!(escape_tmux_format("C# notes"), "C## notes");
}

#[test]
fn escape_tmux_format_escapes_trailing_semicolon() {
    assert_eq!(escape_tmux_format("history;"), "history\\;");
}
