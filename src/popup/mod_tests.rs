use super::*;

#[test]
fn popup_round_trip_keeps_accept_key_command_and_item_score() {
    for key in [
        None,
        Some(""),
        Some("enter"),
        Some("ctrl-t"),
        Some("ctrl-x"),
        Some("ctrl-v"),
    ] {
        let mut opts = SkimOptions::default();
        opts.output_format = Some("custom".into());
        opts.popup_protocol = true;
        let protocol = crate::output::BinOptions::from_opts(&opts);
        let output = SkimOutput {
            final_event: Event::Action(Action::Accept(key.map(str::to_owned))),
            is_abort: false,
            final_key: KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
            query: "query".into(),
            cmd: "final\ncommand".into(),
            selected_items: vec![MatchedItem::new(Arc::new("fileA\n🦀\0".to_owned()), 0, 42)],
            current: None,
            header: "header".into(),
        };
        let mut bytes = Vec::new();
        output.write_output(&mut bytes, &protocol).unwrap();
        let decoded = parse_output(std::str::from_utf8(&bytes).unwrap(), false).unwrap();
        assert!(matches!(decoded.final_event, Event::Action(Action::Accept(token)) if token.as_deref() == key));
        assert_eq!(decoded.cmd, output.cmd);
        assert_eq!(decoded.query, output.query);
        assert_eq!(decoded.header, output.header);
        assert_eq!(decoded.selected_items.len(), 1);
        assert_eq!(decoded.selected_items[0].output(), "fileA\n🦀\0");
        assert_eq!(decoded.selected_items[0].score, 42);
    }
}

// ── PopupWindowDir::from ──────────────────────────────────────────────────

#[test]
fn popup_window_dir_known_values() {
    assert_eq!(PopupWindowDir::from("center"), PopupWindowDir::Center);
    assert_eq!(PopupWindowDir::from("top"), PopupWindowDir::Top);
    assert_eq!(PopupWindowDir::from("bottom"), PopupWindowDir::Bottom);
    assert_eq!(PopupWindowDir::from("left"), PopupWindowDir::Left);
    assert_eq!(PopupWindowDir::from("right"), PopupWindowDir::Right);
}

#[test]
fn popup_window_dir_unknown_falls_back_to_center() {
    assert_eq!(PopupWindowDir::from(""), PopupWindowDir::Center);
    assert_eq!(PopupWindowDir::from("foobar"), PopupWindowDir::Center);
    assert_eq!(PopupWindowDir::from("CENTER"), PopupWindowDir::Center); // case-sensitive
}

// ── popup_name ────────────────────────────────────────────────────────────

#[test]
fn popup_name_defaults_to_skim() {
    let opts = crate::SkimOptions::default();
    assert_eq!(popup_name(&opts), "skim");
}

#[test]
fn popup_name_uses_configured_name() {
    let mut opts = crate::SkimOptions::default();
    opts.popup_name = Some("Command history".to_string());
    assert_eq!(popup_name(&opts), "Command history");
}

// ── sanitize_value ────────────────────────────────────────────────────────

#[test]
fn sanitize_value_no_semicolon() {
    assert_eq!(sanitize_value("hello".to_string()), "hello");
    assert_eq!(sanitize_value("foo=bar".to_string()), "foo=bar");
    assert_eq!(sanitize_value(String::new()), "");
}

#[test]
fn sanitize_value_trailing_semicolon_is_escaped() {
    assert_eq!(sanitize_value("hello;".to_string()), "hello\\;");
    assert_eq!(sanitize_value(";".to_string()), "\\;");
}

#[test]
fn sanitize_value_semicolon_in_middle_unchanged() {
    assert_eq!(sanitize_value("hel;lo".to_string()), "hel;lo");
    assert_eq!(sanitize_value("a;b;c".to_string()), "a;b;c");
}

// ── push_quoted_arg ───────────────────────────────────────────────────────
// `push_quoted_arg` always single-quotes (`util::quote_shell_arg`); it does not read the
// SHELL env var, so these tests need no env setup or serialisation.

#[test]
fn push_quoted_arg_simple_word() {
    let mut s = String::new();
    push_quoted_arg(&mut s, "hello");
    assert_eq!(s, " 'hello'");
}

#[test]
fn push_quoted_arg_spaces_are_quoted() {
    let mut s = String::new();
    push_quoted_arg(&mut s, "hello world");
    // The result must preserve both words and not be a bare unquoted string
    assert!(s.contains("hello"));
    assert!(s.contains("world"));
    assert_ne!(s.trim(), "hello world"); // must be quoted somehow
}

#[test]
fn push_quoted_arg_appends_with_space_prefix() {
    let mut s = String::from("sk");
    push_quoted_arg(&mut s, "--flag");
    assert!(s.starts_with("sk "));
}

// ── SkimPopupOutput ───────────────────────────────────────────────────────

#[test]
fn popup_output_text_returns_line() {
    let out = SkimPopupOutput {
        line: "hello world".to_string(),
    };
    assert_eq!(out.text(), "hello world");
}

// ── check_env ─────────────────────────────────────────────────────────────

#[test]
#[serial_test::serial]
fn check_env_false_when_already_in_popup() {
    // SAFETY: serialised by #[serial]; no concurrent reads of _SKIM_POPUP.
    unsafe { std::env::set_var("_SKIM_POPUP", "1") };
    // Already inside a popup → never re-enter regardless of multiplexer.
    assert!(!check_env());
    unsafe { std::env::remove_var("_SKIM_POPUP") };
}

// ── env helpers ───────────────────────────────────────────────────────────

/// Sets (or removes) an env var and restores the old value on drop.
/// Only use it in `#[serial]` tests: the environment is process-global.
struct EnvVar(&'static str, Option<std::ffi::OsString>);

impl EnvVar {
    fn set(key: &'static str, value: Option<&std::ffi::OsStr>) -> Self {
        let old = std::env::var_os(key);
        // SAFETY: callers are serialised by #[serial]; no concurrent env access.
        unsafe {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
        Self(key, old)
    }
}

impl Drop for EnvVar {
    fn drop(&mut self) {
        // SAFETY: see `EnvVar::set`.
        unsafe {
            match &self.1 {
                Some(v) => std::env::set_var(self.0, v),
                None => std::env::remove_var(self.0),
            }
        }
    }
}

/// A temp dir that holds a file `name` with permission bits `mode`.
fn dir_with_file(name: &str, mode: u32) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(name);
    std::fs::write(&file, "").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
    dir
}

// ── on_path ───────────────────────────────────────────────────────────────
// Use an explicit PATH value: narrowing the process PATH would break tests that spawn `sh` in parallel.

#[test]
fn on_path_false_when_path_unset() {
    assert!(!on_path_in(None, "sk-test-bin"));
}

#[test]
fn on_path_true_when_executable_in_path() {
    let dir = dir_with_file("sk-test-bin", 0o755);
    assert!(on_path_in(Some(dir.path().as_os_str()), "sk-test-bin"));
}

#[test]
fn on_path_false_when_no_match() {
    let dir = dir_with_file("other-bin", 0o755);
    assert!(!on_path_in(Some(dir.path().as_os_str()), "sk-test-bin"));
}

#[test]
fn on_path_false_when_not_executable() {
    let dir = dir_with_file("sk-test-bin", 0o644);
    assert!(!on_path_in(Some(dir.path().as_os_str()), "sk-test-bin"));
}

// ── is_available ──────────────────────────────────────────────────────────

/// Prepends `dir` to PATH. It only adds entries, so concurrent tests still find `sh`.
fn prepend_path(dir: &std::path::Path) -> EnvVar {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let new = std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&old))).unwrap();
    EnvVar::set("PATH", Some(&new))
}

#[test]
#[serial_test::serial]
fn tmux_is_available_needs_env() {
    let bin = dir_with_file("tmux", 0o755);
    let _path = prepend_path(bin.path());

    let _env = EnvVar::set("TMUX", Some("1".as_ref()));
    assert!(tmux::is_available());
    let _env = EnvVar::set("TMUX", None);
    assert!(!tmux::is_available());
}

#[test]
#[serial_test::serial]
fn zellij_is_available_needs_env() {
    let bin = dir_with_file("zellij", 0o755);
    let _path = prepend_path(bin.path());

    let _env = EnvVar::set("ZELLIJ", Some("0".as_ref()));
    assert!(zellij::is_available());
    let _env = EnvVar::set("ZELLIJ", None);
    assert!(!zellij::is_available());
}

// ── check_env (controlled environment) ───────────────────────────────────

#[test]
#[serial_test::serial]
fn check_env_true_only_with_available_multiplexer() {
    let bin = dir_with_file("zellij", 0o755);
    let _path = prepend_path(bin.path());
    let _popup = EnvVar::set("_SKIM_POPUP", None);
    let _tmux = EnvVar::set("TMUX", None);

    let _zellij = EnvVar::set("ZELLIJ", Some("0".as_ref()));
    assert!(check_env());
    let _zellij = EnvVar::set("ZELLIJ", None);
    assert!(!check_env());
}

// ── create_ipc_dir ────────────────────────────────────────────────────────

#[test]
fn create_ipc_dir_is_private_and_removed_on_drop() {
    use std::os::unix::fs::PermissionsExt as _;
    let base = tempfile::tempdir().unwrap();
    let dir = create_ipc_dir(base.path()).expect("dir should be created");
    let path = dir.0.clone();
    assert!(path.starts_with(base.path()));
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
    drop(dir);
    assert!(!path.exists());
}

#[test]
fn create_ipc_dir_returns_none_on_failure() {
    let base = tempfile::tempdir().unwrap();
    assert!(create_ipc_dir(&base.path().join("missing")).is_none());
}
