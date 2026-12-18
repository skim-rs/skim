//! Tmux & Zellij integration utilities.
//!
//! This module provides functionality for running skim within tmux/zellij panes,
//! allowing skim to be used as a tmux popup or split pane.

mod tmux;
mod zellij;

use std::borrow::Cow;
use std::fmt::Write as FmtWrite;
use std::io::{BufRead as _, BufReader, BufWriter, IsTerminal as _, Write as _};
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use nix::sys::stat::Mode;
use nix::unistd::{AccessFlags, access, mkfifo};

use crate::item::MatchedItem;
use crate::tui::Event;
use crate::tui::actions::Action;
use crate::{SkimItem, SkimOptions, SkimOutput};

use tmux::TmuxPopup;
use zellij::ZellijPopup;

#[derive(Debug, PartialEq, Eq)]
enum PopupWindowDir {
    Center,
    Top,
    Bottom,
    Left,
    Right,
}

/// Pane name used for the popup when `--border-label` is not set.
const DEFAULT_POPUP_NAME: &str = "skim";

/// The name of the popup pane, taken from `--popup-name` (alias
/// `--border-label`, matching fzf, where the border label doubles as the pane
/// name). Zellij always shows a name, so it falls back to
/// [`DEFAULT_POPUP_NAME`]; tmux only gets a title when one is set.
fn popup_name(options: &SkimOptions) -> &str {
    options.popup_name.as_deref().unwrap_or(DEFAULT_POPUP_NAME)
}

impl From<&str> for PopupWindowDir {
    fn from(value: &str) -> Self {
        use PopupWindowDir::{Bottom, Center, Left, Right, Top};
        match value {
            "top" => Top,
            "bottom" => Bottom,
            "left" => Left,
            "right" => Right,
            _ => Center, // includes "center" and all unknown values
        }
    }
}

trait SkimPopup {
    fn from_options(options: &SkimOptions) -> Box<dyn SkimPopup>
    where
        Self: Sized;
    fn add_env(&mut self, key: &str, value: &str);
    fn run_and_wait(&mut self, command: &str) -> std::io::Result<ExitStatus>;
}

struct SkimPopupOutput {
    line: String,
}

impl SkimItem for SkimPopupOutput {
    fn text(&self) -> Cow<'_, str> {
        Cow::from(&self.line)
    }
}

const ZELLIJ_POPUP: &str = "zellij";

/// Whether this process was launched as the popup child, not from inside it.
#[doc(hidden)]
#[must_use]
pub fn is_popup_child() -> bool {
    std::env::var("_SKIM_POPUP").is_ok_and(|value| {
        value.split_once(':').is_some_and(|(backend, pid)| {
            matches!(backend, "tmux" | ZELLIJ_POPUP) && pid.parse::<u32>() == Ok(std::process::id())
        })
    })
}

/// Zooms the Zellij popup skim runs in to the whole tab, and back (`toggle-zoom`).
///
/// tmux popups cannot be zoomed, so this does nothing outside of a Zellij popup.
pub(crate) fn toggle_zoom(zoomed: &mut bool) {
    use std::process::{Command, Stdio};

    if !std::env::var("_SKIM_POPUP").is_ok_and(|value| value.split(':').next() == Some(ZELLIJ_POPUP)) {
        return;
    }
    let (Ok(pane), Ok(geometry)) = (std::env::var("ZELLIJ_PANE_ID"), std::env::var("_SKIM_POPUP_GEOMETRY")) else {
        return;
    };
    let [x, y, width, height] = if *zoomed {
        let [x, y, width, height] = geometry.split(',').collect::<Vec<_>>()[..] else {
            return;
        };
        [x, y, width, height]
    } else {
        ["0", "0", "100%", "100%"]
    };
    if Command::new("zellij")
        .args(["action", "change-floating-pane-coordinates", "--pane-id", &pane])
        .args(["-x", x, "-y", y, "--width", width, "--height", height])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
    {
        *zoomed = !*zoomed;
    }
}

/// Returns true if a compatible multiplexer is running and we are not already in a popup
/// (`$_SKIM_POPUP`)
#[must_use]
pub fn check_env() -> bool {
    std::env::var("_SKIM_POPUP").is_err() && (tmux::is_available() || zellij::is_available())
}

/// Run skim in a tmux popup
///
/// This will extract the tmux options, then build a new sk command
/// without them and send it to tmux in a popup.
///
/// # Panics
///
/// Panics if the temporary directory for IPC cannot be created.
#[allow(clippy::too_many_lines)]
#[must_use]
pub fn run_with(opts: &SkimOptions) -> Option<SkimOutput> {
    let temp_dir = create_ipc_dir(&std::env::temp_dir())?;

    debug!("Created temp dir {}", temp_dir.0.display());
    let tmp_stdout = temp_dir.0.join("stdout");
    let tmp_stdin = temp_dir.0.join("stdin");

    let has_piped_input = !std::io::stdin().is_terminal();
    let mut stdin_reader = BufReader::new(std::io::stdin());
    let line_ending = if opts.read0 { b'\0' } else { b'\n' };

    let stop_reading = Arc::new(AtomicBool::new(false));
    let _stdin_handle = if has_piped_input {
        debug!("Reading stdin and piping to fifo");

        // Create a named pipe (FIFO)
        // This allows the nested skim to continuously read as data arrives
        let stdin_path_str = tmp_stdin
            .to_str()
            .unwrap_or_else(|| panic!("Failed to convert stdin path to string"));
        mkfifo(stdin_path_str, Mode::S_IRUSR | Mode::S_IWUSR)
            .unwrap_or_else(|e| panic!("Failed to create fifo {}: {}", tmp_stdin.display(), e));

        let tmp_stdin_clone = tmp_stdin.clone();
        let stop_flag = Arc::clone(&stop_reading);
        Some(thread::spawn(move || {
            debug!("Opening fifo for writing (may block until reader starts)");
            let stdin_f = std::fs::File::create(tmp_stdin_clone.clone())
                .unwrap_or_else(|e| panic!("Failed to open fifo {}: {}", tmp_stdin_clone.display(), e));
            debug!("Fifo opened for writing");
            let mut stdin_writer = BufWriter::new(stdin_f);
            loop {
                // Check if we should stop reading
                if stop_flag.load(Ordering::Relaxed) {
                    debug!("Stop signal received, exiting stdin reader thread");
                    break;
                }

                let mut buf = vec![];
                match stdin_reader.read_until(line_ending, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        debug!("Read {n} bytes from stdin");
                        if let Err(e) = stdin_writer.write_all(&buf) {
                            debug!("Exit error (silent): failed to write bytes: {e}");
                            break;
                        }
                    }
                    Err(e) => {
                        error!("Failed to read from stdin: {e}");
                        break;
                    }
                }
            }
            // Ensure all buffered data is written to the file
            let _ = stdin_writer.flush();
        }))
    } else {
        None
    };

    // Build args to send to downstream sk invocation
    let mut stripped_shell_cmd = String::new();
    let mut prev_is_popup = false;
    // We keep argv[0] to use in the popup's command
    for arg in std::env::args() {
        debug!("Got arg {arg}");
        if prev_is_popup {
            prev_is_popup = false;
            if !arg.starts_with('-') {
                continue;
            }
        }
        if arg == "--tmux" || arg == "--popup" {
            debug!("Found popup arg, skipping this and the next");
            prev_is_popup = true;
            continue;
        } else if arg.starts_with("--tmux=") || arg.starts_with("--popup=") {
            debug!("Found equal popup arg, skipping");
            continue;
        }
        push_quoted_arg(&mut stripped_shell_cmd, &arg);
    }
    if has_piped_input {
        let _ = write!(stripped_shell_cmd, " <{}", tmp_stdin.display());
    }
    // The multiplexer attaches the child's stdout to the popup, not to this process.
    let _ = write!(stripped_shell_cmd, " >{}", tmp_stdout.display());

    // Select the multiplexer for the popup.
    let (mut popup, multiplexer): (Box<dyn SkimPopup>, _) = if zellij::is_available() {
        (ZellijPopup::from_options(opts), ZELLIJ_POPUP)
    } else if tmux::is_available() {
        (TmuxPopup::from_options(opts), "tmux")
    } else {
        panic!("You shouldn't have been able to get here");
    };

    for (name, value) in std::env::vars() {
        if name.starts_with("SKIM") || name == "PATH" || name.starts_with("RUST") {
            debug!("adding {name} = {value} to the command's env");
            popup.add_env(&name, &value);
        }
    }
    // exec keeps the shell's PID so only this sk process writes protocol output.
    let stripped_shell_cmd = format!("_SKIM_POPUP={multiplexer}:$$ exec{stripped_shell_cmd}");
    debug!("build cmd {stripped_shell_cmd}");
    let status = popup
        .run_and_wait(&stripped_shell_cmd)
        .unwrap_or_else(|e| panic!("Popup invocation of {stripped_shell_cmd} failed with {e}"));

    // Signal the stdin thread to stop and wait for it to exit
    stop_reading.store(true, Ordering::Relaxed);

    let is_abort = !status.success();
    let output = std::fs::read_to_string(tmp_stdout).unwrap_or_default();
    parse_output(&output, is_abort).or_else(|| {
        is_abort.then(|| SkimOutput {
            final_event: Event::Action(Action::Abort),
            is_abort,
            final_key: KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
            query: String::new(),
            cmd: String::new(),
            selected_items: Vec::new(),
            current: None,
            header: String::new(),
        })
    })
}

fn take_record<'a>(input: &mut &'a str) -> Option<&'a str> {
    let (len, rest) = input.split_once(':')?;
    let len = len.parse().ok()?;
    let (record, rest) = rest.split_at_checked(len)?;
    *input = rest;
    Some(record)
}

fn parse_output(mut input: &str, is_abort: bool) -> Option<SkimOutput> {
    let item = |line: &str, score| MatchedItem::new(Arc::new(SkimPopupOutput { line: line.to_owned() }), 0, score);
    let query = take_record(&mut input)?.to_owned();
    let cmd = take_record(&mut input)?.to_owned();
    let header = take_record(&mut input)?.to_owned();
    let current = take_record(&mut input)?;
    let current = (!current.is_empty()).then(|| item(current, 0));
    let accept = match take_record(&mut input)? {
        "0" => None,
        "1" => Some(take_record(&mut input)?.to_owned()),
        _ => return None,
    };
    let mut selected_items = Vec::new();
    while !input.is_empty() {
        let line = take_record(&mut input)?;
        let score = take_record(&mut input)?.parse().ok()?;
        selected_items.push(item(line, score));
    }
    Some(SkimOutput {
        final_event: Event::Action(if is_abort {
            Action::Abort
        } else {
            Action::Accept(accept)
        }),
        is_abort,
        final_key: KeyEvent::new(KeyCode::Enter, KeyModifiers::empty()),
        query,
        cmd,
        selected_items,
        current,
        header,
    })
}

fn push_quoted_arg(args_str: &mut String, arg: &str) {
    let _ = write!(args_str, " {}", crate::util::quote_shell_arg(arg));
}

/// Removes the IPC directory on drop, so it is also cleaned up when a panic unwinds.
struct IpcDir(PathBuf);

impl Drop for IpcDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Create a private (0700) IPC dir in `base`. `create` fails if the path exists, so it cannot be hijacked.
fn create_ipc_dir(base: &Path) -> Option<IpcDir> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = base.join(format!("sk-popup-{}-{nanos}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
    Some(IpcDir(dir))
}

fn on_path(bin: &str) -> bool {
    on_path_in(std::env::var_os("PATH").as_deref(), bin)
}

fn on_path_in(path: Option<&std::ffi::OsStr>, bin: &str) -> bool {
    path.is_some_and(|path| {
        std::env::split_paths(path).any(|dir| {
            let p = dir.join(bin);
            p.is_file() && access(&p, AccessFlags::X_OK).is_ok()
        })
    })
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
