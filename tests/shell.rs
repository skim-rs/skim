//! Run the shipped scripts and the CLI generators in clean shell processes.
#![cfg(all(unix, feature = "cli"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[allow(dead_code, missing_docs)]
mod common;
use common::zellij::Keys::*;
use common::zellij::ZellijController;

fn find_shell(executable: &str) -> Option<PathBuf> {
    match which::which(executable) {
        Ok(path) => Some(path),
        Err(err) => {
            assert!(
                std::env::var_os("SKIM_TEST_SHELLS_REQUIRED").is_none(),
                "{executable}: {err}"
            );
            eprintln!("skipping {executable}: {err}");
            None
        }
    }
}

fn check_shell(executable: &str, shell: &str, extension: &str, args: &[&str]) {
    let Some(executable_path) = find_shell(executable) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cwd = dir.path();
    let command = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", cwd)
            .env("ZDOTDIR", cwd)
            .env("XDG_CONFIG_HOME", cwd)
            .env("XDG_DATA_HOME", cwd)
            .env("INPUTRC", "/dev/null")
            .env("TERM", "dumb")
            .env("LC_ALL", "C")
            .current_dir(cwd);
        cmd
    };
    for name in ["generated", "bindings"] {
        let mut sk = command(Path::new(env!("CARGO_BIN_EXE_sk")));
        sk.args(["--shell", shell]);
        if name == "bindings" {
            sk.arg("--shell-bindings");
        }
        let output = sk.output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        fs::write(cwd.join(format!("{name}.{extension}")), output.stdout).unwrap();
    }
    let shipped = format!("completion.{extension}");
    fs::copy(root.join("shell").join(&shipped), cwd.join(shipped)).unwrap();
    let check = format!("check.{extension}");
    fs::copy(root.join("tests/shell").join(&check), cwd.join(&check)).unwrap();
    let output = command(&executable_path)
        .args(args)
        .arg(cwd.join(check))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    // Interactive Bash runs without a controlling terminal in nextest.
    let unexpected = stderr
        .lines()
        .filter(|line| {
            !(shell == "bash"
                && (line.contains("cannot set terminal process group")
                    || line.ends_with("no job control in this shell")))
        })
        .collect::<Vec<_>>();
    assert!(
        output.status.success() && unexpected.is_empty(),
        "{shell} checks failed ({}):\n{}\n{stderr}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn bash_scripts() {
    check_shell("bash", "bash", "bash", &["--noprofile", "--norc", "-i"]);
}

#[test]
fn zsh_scripts() {
    check_shell("zsh", "zsh", "zsh", &["-f", "-i"]);
}

#[test]
fn fish_scripts() {
    check_shell("fish", "fish", "fish", &["--no-config"]);
}

#[test]
fn nushell_scripts() {
    check_shell("nu", "nushell", "nu", &["--no-config-file"]);
}

fn generate_bindings(shell: &str) -> Vec<u8> {
    let output = Command::new(common::SK)
        .args(["--shell", shell, "--shell-bindings"])
        .env_remove("SKIM_DEFAULT_OPTIONS")
        .env_remove("SKIM_OPTIONS_FILE")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn exercise_widgets(shell: &str, rc_name: &str, rc: &str, args: &str) {
    // Nushell has its own redirection syntax and a builtin `pwd`.
    let (executable, redirect, pwd) = match shell {
        "nushell" => ("nu", "out>", "^pwd -P"),
        _ => (shell, ">", "pwd -P"),
    };
    let Some(executable) = find_shell(executable) else {
        return;
    };
    let pane = ZellijController::new().unwrap();
    let dir = pane.tempdir.path();
    let quote = |path: &Path| shlex::try_quote(path.to_str().unwrap()).unwrap().into_owned();
    let home = quote(dir);
    let save_to = |name| format!(" {redirect} {}", quote(&dir.join(name)));
    let assert_result = |name, expected: &str| {
        pane.until(|_| fs::read_to_string(dir.join(name)).is_ok_and(|text| text.trim_end() == expected))
            .unwrap_or_else(|err| panic!("{shell}: expected {expected:?} in {name}: {err}"));
    };
    let wait_prompt = || {
        pane.until(|lines| lines.first().is_some_and(|line| line.trim_end() == "widget-shell>"))
            .unwrap_or_else(|err| panic!("{shell}: shell prompt not ready: {err}"));
    };
    let wait_screen = |parts: &[&str], absent: &str| {
        pane.until(|lines| {
            let screen = lines.join("\n");
            parts.iter().all(|part| screen.contains(part)) && !screen.contains(absent)
        })
        .unwrap_or_else(|err| panic!("{shell}: expected {parts:?} without {absent:?}: {err}"));
    };
    fs::write(dir.join("bindings"), generate_bindings(shell)).unwrap();
    fs::write(dir.join(rc_name), rc).unwrap();
    fs::create_dir(dir.join("bin")).unwrap();
    std::os::unix::fs::symlink(common::SK, dir.join("bin/sk")).unwrap();
    for name in ["decoy dir", "selected dir"] {
        fs::create_dir(dir.join(name)).unwrap();
    }
    fs::write(dir.join("completion target"), "completed path\n").unwrap();
    fs::write(dir.join("completion decoy"), "wrong path\n").unwrap();
    // Start the user's shell in the existing pane, using only the test startup files.
    let launch = format!(
        "cd {home} && exec env -i TERM=xterm-256color HOME={home} ZDOTDIR={home} XDG_CONFIG_HOME={home} INPUTRC=/dev/null PATH={home}/bin:\"$PATH\" {} {args}",
        quote(&executable)
    );
    pane.send_keys(&[Str(&launch), Enter]).unwrap();
    wait_screen(&["widget-shell>"], "exec env");

    if matches!(shell, "bash" | "zsh") {
        pane.send_keys(&[Str("cat completion**")]).unwrap();
        wait_screen(&["widget-shell> cat completion**"], "picker>");
        pane.send_keys(&[Tab]).unwrap();
        wait_screen(
            &["picker> completion", "completion target", "completion decoy"],
            "command not found",
        );
        pane.send_keys(&[Str(" target")]).unwrap();
        wait_screen(
            &["picker> completion target", "completion target", "1/"],
            "completion decoy",
        );
        pane.send_keys(&[Enter]).unwrap();
        wait_screen(&["widget-shell>", "completion", "target"], "picker>");
        pane.send_keys(&[Str(&save_to("completion-result")), Enter]).unwrap();
        assert_result("completion-result", "completed path");
        wait_prompt();
    }

    pane.send_keys(&[Str("printf '%s\\n' "), Ctrl(&Key('t'))]).unwrap();
    wait_screen(&["picker>", "decoy file", "selected file", "2/2"], "command not found");
    pane.send_keys(&[Str("selected")]).unwrap();
    wait_screen(&["picker> selected", "selected file", "1/2"], "decoy file");
    pane.send_keys(&[Enter]).unwrap();
    wait_screen(&["widget-shell>", "selected"], "picker>");
    pane.send_keys(&[Str(&save_to("file-result")), Enter]).unwrap();
    assert_result("file-result", "selected file");
    wait_prompt();

    let history_command = format!("printf '%s\\n' history_target{}", save_to("history-result"));
    pane.send_keys(&[Str(&history_command), Enter]).unwrap();
    assert_result("history-result", "history_target");
    fs::remove_file(dir.join("history-result")).unwrap();
    pane.send_keys(&[Str("clear"), Enter]).unwrap();
    wait_screen(&["widget-shell>"], "history_target");
    pane.send_keys(&[Ctrl(&Key('r'))]).unwrap();
    wait_screen(&["picker>", "history_target"], "command not found");
    pane.send_keys(&[Str("history_target")]).unwrap();
    wait_screen(&["picker> history_target", "1/"], "command not found");
    pane.send_keys(&[Enter]).unwrap();
    wait_screen(&["widget-shell>", "history_target"], "picker>");
    pane.send_keys(&[Enter]).unwrap();
    assert_result("history-result", "history_target");
    wait_prompt();

    pane.send_keys(&[Alt(&Key('c'))]).unwrap();
    wait_screen(&["picker>", "decoy dir", "selected dir", "2/2"], "command not found");
    pane.send_keys(&[Str("selected")]).unwrap();
    wait_screen(&["picker> selected", "selected dir", "1/2"], "decoy dir");
    pane.send_keys(&[Enter]).unwrap();
    wait_prompt();
    pane.send_keys(&[Str(pwd), Str(&save_to("cwd-result")), Enter]).unwrap();
    let expected = dir.join("selected dir").canonicalize().unwrap();
    assert_result("cwd-result", expected.to_str().unwrap());
}

const FILE_COMMAND: &str = "printf '%s\\n' 'decoy file' 'selected file'";
const DIR_COMMAND: &str = "printf '%s\\n' 'decoy dir' 'selected dir'";
const OPTIONS: &str = "--height=55% --no-sort --layout=reverse --prompt='picker> '";

#[test]
fn bash_widgets() {
    exercise_widgets(
        "bash",
        "bashrc",
        &format!(
            "PS1='widget-shell> '; unset HISTFILE; set -o emacs; \
         export SKIM_CTRL_T_COMMAND=\"{FILE_COMMAND}\" SKIM_ALT_C_COMMAND=\"{DIR_COMMAND}\" SKIM_DEFAULT_OPTIONS=\"{OPTIONS}\"; source ./bindings; clear"
        ),
        "--noprofile --rcfile ./bashrc -i",
    );
}

#[test]
fn zsh_widgets() {
    exercise_widgets(
        "zsh",
        ".zshrc",
        &format!(
            "PS1='widget-shell> '; HISTSIZE=100; bindkey -e; autoload -Uz compinit; compinit -D; \
         export SKIM_CTRL_T_COMMAND=\"{FILE_COMMAND}\" SKIM_ALT_C_COMMAND=\"{DIR_COMMAND}\" SKIM_DEFAULT_OPTIONS=\"{OPTIONS}\"; source ./bindings; clear"
        ),
        "-i",
    );
}

#[test]
fn fish_widgets() {
    exercise_widgets(
        "fish",
        "fishrc",
        &format!(
            "function fish_prompt; printf 'widget-shell> '; end; set -g fish_greeting ''; \
         set -gx SKIM_CTRL_T_COMMAND \"{FILE_COMMAND}\"; set -gx SKIM_ALT_C_COMMAND \"{DIR_COMMAND}\"; set -gx SKIM_DEFAULT_OPTIONS \"{OPTIONS}\"; \
         source ./bindings; skim_key_bindings; clear"
        ),
        "--no-config -i -C 'source ./fishrc'",
    );
}

#[test]
fn nushell_widgets() {
    exercise_widgets(
        "nushell",
        "config.nu",
        &format!(
            "$env.config.show_banner = false; $env.PROMPT_COMMAND = 'widget-shell> '; $env.PROMPT_COMMAND_RIGHT = ''; $env.PROMPT_INDICATOR = ''; \
         $env.SKIM_CTRL_T_COMMAND = \"{FILE_COMMAND}\"; $env.SKIM_ALT_C_COMMAND = \"{DIR_COMMAND}\"; $env.SKIM_DEFAULT_OPTIONS = \"{OPTIONS}\"; \
         source ./bindings; clear"
        ),
        "--config ./config.nu",
    );
}
