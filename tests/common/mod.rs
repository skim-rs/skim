#[macro_use]
pub mod insta;
// Zellij-backed end-to-end harness. Cross-platform (Zellij 0.44+ and the
// in-process PTY both run on Windows), so it is not gated to unix.
#[macro_use]
pub mod zellij;

/// Build an echo command for the fixed snapshot fixtures, which contain no literal quotes.
pub fn echo_command(args: &str) -> String {
    #[cfg(unix)]
    {
        format!("echo {args}")
    }
    #[cfg(windows)]
    {
        // CMD echo keeps argument quotes; remove them after storing the expanded fixture.
        format!(r#"set skim_test_echo={args}&cmd /v:on /c echo !skim_test_echo:"=!"#)
    }
}

/// Raw binary path. Use `Command::new(SK)` to spawn directly; apply
/// `SKIM_ENV_REMOVES` via `.env_remove()` on the command when needed.
/// For shell-command strings (e.g. sent to tmux) prepend `SKIM_SHELL_ENV_CLEAR`.
pub static SK: &str = env!("CARGO_BIN_EXE_sk");

/// `SK` quoted for a bash command line: the path is absolute and can contain spaces.
/// Forward slashes on Windows only: bash treats `\` as an escape there, on Unix it is a valid name byte.
pub fn sk_sh() -> String {
    let sk = if cfg!(windows) {
        SK.replace('\\', "/")
    } else {
        SK.to_owned()
    };
    shlex::try_quote(&sk).unwrap().into_owned()
}

/// Environment variables that sk tests must clear so `SKIM_DEFAULT_OPTIONS`
/// and friends don't leak in from the outer test environment.
pub const SKIM_ENV_REMOVES: &[&str] = &["SKIM_DEFAULT_OPTIONS", "SKIM_DEFAULT_COMMAND", "SKIM_OPTIONS_FILE"];

/// Shell-level env-clearing prefix for embedding sk in a shell command string
/// (e.g. commands sent to a tmux pane via `send-keys`).
#[cfg(unix)]
pub const SKIM_SHELL_ENV_CLEAR: &str = "SKIM_DEFAULT_OPTIONS= SKIM_DEFAULT_COMMAND= SKIM_OPTIONS_FILE= ";
#[cfg(windows)]
pub const SKIM_SHELL_ENV_CLEAR: &str = "";
