use std::io::{BufWriter, stderr};
use std::ops::{Deref, DerefMut};
use std::process::Stdio;
use std::sync::Once;

use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, KeyEventKind,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{self, cursor};
use eyre::Result;
use futures_core::Stream as _;
use ratatui::layout::Rect;
use ratatui::prelude::{Backend, CrosstermBackend};
use ratatui::{TerminalOptions, Viewport};
use tokio::sync::mpsc::{Receiver, Sender, channel};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::util::cursor_pos_from_tty;
use super::{Event, QueuedEvent, Size, TICK_RATE};

static PANIC_HOOK_SET: Once = Once::new();

/// Terminal user interface handler for skim
#[allow(clippy::struct_excessive_bools)]
pub struct Tui<B: Backend = ratatui::backend::CrosstermBackend<BufWriter<std::io::Stderr>>>
where
    B::Error: Send + Sync + 'static,
{
    /// The ratatui terminal instance
    pub terminal: ratatui::Terminal<B>,
    /// Background task handle for event polling
    pub task: Option<JoinHandle<()>>,
    /// Receiver for TUI events
    pub event_rx: Receiver<QueuedEvent>,
    /// Sender for TUI events
    pub event_tx: Sender<QueuedEvent>,
    /// Tick rate for updates (ticks per second)
    pub tick_rate: f64,
    /// Token for cancelling background tasks
    pub cancellation_token: CancellationToken,
    /// Whether running in fullscreen mode
    pub is_fullscreen: bool,
    /// Inline area with the desired height, before clamping to the terminal size.
    rect: Option<Rect>,
    /// Whether the inline viewport is zoomed to the full alternate screen (`toggle-zoom`)
    pub(crate) zoomed: bool,
    enable_mouse: bool,
    pub(crate) no_clear: bool,
    exited: bool,
}

impl Tui {
    /// Creates a TUI with the default backend (buffered stderr) and the specified height
    ///
    /// # Errors
    ///
    /// Returns an error if the TUI backend cannot be initialized.
    pub fn new_with_height(height: Size) -> Result<Self> {
        let backend = CrosstermBackend::new(std::io::BufWriter::new(stderr()));
        Self::new_with_height_and_backend(backend, height)
    }
    /// Disable mouse handling.
    /// Needs to be called before enter.
    pub fn disable_mouse(&mut self) -> &mut Self {
        self.enable_mouse = false;
        self
    }
}

impl<B: Backend> Tui<B>
where
    B::Error: Send + Sync + 'static,
{
    /// Creates a new TUI with the specified backend and height
    ///
    /// # Errors
    ///
    /// Returns an error if the terminal size cannot be determined or setup fails.
    ///
    /// # Panics
    ///
    /// Panics if the terminal size cannot be read from the backend.
    pub fn new_with_height_and_backend(backend: B, height: Size) -> Result<Self> {
        let event_channel = channel(1024 * 1024);

        let term_height = backend.size().expect("Failed to get terminal height").height;
        let lines = match height {
            Size::Percent(100) => None,
            Size::Fixed(lines) => Some(lines),
            Size::Percent(p) => Some(term_height * p / 100),
            Size::Neg(lines) => Some(term_height.saturating_sub(lines)),
        };

        let rect: Option<Rect>;
        let viewport = if let Some(desired_height) = lines {
            // Until https://github.com/crossterm-rs/crossterm/issues/919 is fixed, we need to do it ourselves
            let cursor_pos = cursor_pos_from_tty()?;
            let mut y = cursor_pos.1 - 1;
            let height = desired_height.min(term_height);
            if term_height - cursor_pos.1 < height {
                let to_scroll = height - (term_height - cursor_pos.1) - 1;
                crossterm::execute!(stderr(), crossterm::terminal::ScrollUp(to_scroll))?;
                y = y.saturating_sub(to_scroll);
            }
            let width = backend.size().expect("Failed to get terminal width").width - 1;
            rect = Some(Rect::new(0, y, width, desired_height));
            Viewport::Fixed(Rect::new(0, y, width, height))
        } else {
            rect = None;
            Viewport::Fullscreen
        };

        set_panic_hook();
        Ok(Self {
            terminal: ratatui::Terminal::with_options(backend, TerminalOptions { viewport })?,
            task: None,
            rect,
            event_rx: event_channel.1,
            event_tx: event_channel.0,
            tick_rate: f64::from(TICK_RATE),
            cancellation_token: CancellationToken::default(),
            is_fullscreen: lines.is_none(),
            zoomed: false,
            enable_mouse: true,
            no_clear: false,
            exited: false,
        })
    }

    /// Enters the TUI by enabling raw mode and starting event handling
    ///
    /// # Errors
    ///
    /// Returns an error if enabling raw mode or mouse capture fails.
    pub fn enter(&mut self) -> Result<()> {
        self.enter_terminal()?;
        self.start();
        Ok(())
    }

    /// Enables terminal modes and enters the alternate screen without starting event polling.
    ///
    /// This lets callers run terminal queries after alternate-screen entry but
    /// before the event stream starts reading terminal input.
    ///
    /// # Errors
    ///
    /// Returns an error if enabling raw mode or terminal features fails.
    pub fn enter_terminal(&mut self) -> Result<()> {
        // Keep cleanup enabled if setup fails after raw mode is enabled.
        self.exited = false;
        crossterm::terminal::enable_raw_mode()?;
        // On Windows, install a console ctrl handler so that CTRL_C_EVENT
        // performs terminal cleanup instead of killing the process abruptly.
        #[cfg(windows)]
        super::windows::install_ctrl_c_handler()?;

        self.execute_enter()?;
        Ok(())
    }

    /// Exits the TUI by stopping event handling and disabling raw mode
    ///
    /// # Errors
    ///
    /// Returns an error if disabling raw mode or mouse capture fails.
    pub fn exit(&mut self) -> Result<()> {
        self.stop();
        if self.exited {
            return Ok(());
        }
        let unzoom = if self.zoomed { self.toggle_zoom() } else { Ok(()) };
        let cleanup = cleanup_terminal(self.no_clear && !self.zoomed);
        #[cfg(windows)]
        super::windows::uninstall_ctrl_c_handler();
        if cleanup.is_ok() && unzoom.is_err() {
            self.exited = true;
        }
        unzoom?;
        cleanup?;
        if self.no_clear || !self.is_fullscreen {
            let area = self.get_frame().area();
            if self.no_clear {
                // Put stdout and the shell below the retained interface, scrolling if needed.
                self.set_cursor_position((area.x, area.bottom().saturating_sub(1)))?;
                crossterm::execute!(stderr(), crossterm::style::Print("\r\n"))?;
            } else {
                let orig = ratatui::layout::Position { x: area.x, y: area.y };
                crossterm::execute!(
                    stderr(),
                    cursor::MoveTo(orig.x, orig.y),
                    Clear(ClearType::FromCursorDown)
                )?;
                self.set_cursor_position(orig)?;
            }
        }
        self.exited = true;
        Ok(())
    }
    /// Stops the TUI event loop
    /// Equivalent to `self.cancel()`
    pub fn stop(&self) {
        self.cancel();
    }
    /// Forces the next [`draw`](ratatui::Terminal::draw) to repaint every cell.
    ///
    /// ratatui only writes cells that differ from the previously drawn buffer.
    /// After the display has been disturbed out from under it — e.g. an
    /// `execute` action that ran a child program and re-entered the alternate
    /// screen — that cached buffer is stale and a normal draw would leave the
    /// screen partially blank. Resetting *both* double buffers makes the next
    /// draw diff against an empty buffer and thus repaint everything.
    ///
    /// Unlike [`ratatui::Terminal::clear`], this performs no cursor-position
    /// query (which crossterm writes to stdout and which stalls when stdout is
    /// redirected), and it is viewport-agnostic (works for fullscreen and
    /// inline layouts alike).
    pub fn force_full_redraw(&mut self) {
        self.terminal.swap_buffers();
        self.terminal.swap_buffers();
    }
    /// Stops the input reader and waits for it to release the terminal.
    ///
    /// Unlike [`stop`](Self::stop), this blocks until the background task has
    /// observed the cancellation and dropped its `EventStream`, so crossterm's
    /// internal reader thread has stopped reading the terminal before this
    /// returns. Call this before handing the terminal to a foreground child
    /// process (e.g. an `execute` action): otherwise skim's reader competes
    /// with the child for keystrokes and interactive TUIs appear to freeze.
    ///
    /// Restart the reader afterwards with [`start`](Self::start).
    ///
    /// # Panics
    ///
    /// Panics if called from outside a multi-threaded Tokio runtime, since it
    /// uses `block_in_place` to await the reader task from synchronous code.
    pub fn stop_and_join(&mut self) {
        self.cancel();
        if let Some(task) = self.task.take() {
            // We are on a synchronous call stack nested inside the async event
            // loop. `block_in_place` moves this worker off the async pool so we
            // can block on the task's completion without starving the runtime.
            let _ = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(task));
        }
    }
    /// Cancels all background tasks
    pub fn cancel(&self) {
        self.cancellation_token.cancel();
    }
    /// Starts the event loop for handling keyboard and timer events
    pub fn start(&mut self) {
        let tick_delay = std::time::Duration::from_secs_f64(1.0 / self.tick_rate);
        let event_tx_clone = self.event_tx.clone();
        // Cancel any previously running reader before spawning a new one.
        if self.task.is_some() {
            self.cancel();
        }
        // Install a fresh cancellation token: a `CancellationToken` stays
        // cancelled once cancelled, so reusing the old one (after `stop`,
        // `stop_and_join`, or a prior `start`) would make the new task observe
        // the cancellation immediately and exit without reading any input.
        // This is what lets the reader resume after an `execute` action.
        self.cancellation_token = CancellationToken::new();
        let cancellation_token_clone = self.cancellation_token.clone();
        self.task = Some(tokio::spawn(async move {
            let mut reader = crossterm::event::EventStream::new();
            let mut tick_interval = tokio::time::interval(tick_delay);
            loop {
                let tick_delay = tick_interval.tick();
                let crossterm_event = std::future::poll_fn(|cx| std::pin::Pin::new(&mut reader).poll_next(cx));
                tokio::select! {
                    () = cancellation_token_clone.cancelled() => {
                        break;
                    }
                    maybe_event = crossterm_event => {
                      match maybe_event {
                        Some(Ok(crossterm::event::Event::Key(key))) => {
                          if key.kind == KeyEventKind::Press {
                            _ = event_tx_clone.try_send(Event::Key(key).into());
                          }
                        }
                        Some(Ok(crossterm::event::Event::Paste(text))) => {
                          _ = event_tx_clone.try_send(Event::Paste(text).into());
                        }
                        Some(Ok(crossterm::event::Event::Mouse(mouse))) => {
                          _ = event_tx_clone.try_send(Event::Mouse(mouse).into());
                        }
                        Some(Ok(crossterm::event::Event::Resize(cols, rows))) => {
                          _ = event_tx_clone.try_send(Event::Resize(cols, rows).into());
                          _ = event_tx_clone.try_send(Event::Render.into());
                        }
                        Some(Err(e)) => {
                          _ = event_tx_clone.try_send(Event::Error(e.to_string()).into());
                        }
                        None | Some(Ok(_)) => {},
                      }
                    },
                    _ = tick_delay => {
                        _ = event_tx_clone.try_send(Event::Heartbeat.into());
                    },
                }
            }
        }));
    }

    /// Queues a plain event or an event with dispatch requirements without waiting.
    ///
    /// # Errors
    ///
    /// Returns an error if the channel is full or closed.
    pub fn queue_event(&self, event: impl Into<QueuedEvent>) -> Result<()> {
        self.event_tx.try_send(event.into())?;
        Ok(())
    }

    /// Gets the next event from the event queue.
    pub async fn next(&mut self) -> Option<QueuedEvent> {
        self.event_rx.recv().await
    }

    /// Gets the next event without waiting.
    ///
    /// # Errors
    ///
    /// Returns an error if the queue is empty or disconnected.
    pub fn try_next(&mut self) -> Result<QueuedEvent, tokio::sync::mpsc::error::TryRecvError> {
        self.event_rx.try_recv()
    }

    fn execute_enter(&mut self) -> Result<()> {
        self.exited = false;
        crossterm::execute!(stderr(), EnableBracketedPaste)?;
        if self.enable_mouse {
            crossterm::execute!(stderr(), EnableMouseCapture)?;
        }
        if self.is_fullscreen || self.zoomed {
            crossterm::execute!(stderr(), EnterAlternateScreen, cursor::Hide)?;
        }
        if let Err(e) = crossterm::execute!(
            stderr(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        ) {
            warn!("Failed to enable keyboard enhancement flags: {e}");
        }
        if !self.is_fullscreen && !self.zoomed {
            // Clear existing shell text without Terminal::clear's cursor-position query.
            let area = self.get_frame().area();
            self.resize(area)?;
        }
        Ok(())
    }

    fn execute_leave(&self) -> Result<()> {
        crossterm::execute!(stderr(), DisableBracketedPaste)?;
        if self.enable_mouse {
            crossterm::execute!(stderr(), DisableMouseCapture)?;
        }
        if let Err(e) = crossterm::execute!(stderr(), PopKeyboardEnhancementFlags) {
            warn!("Failed to remove keyboard enhancement flags: {e}");
        }
        if self.is_fullscreen || self.zoomed {
            crossterm::execute!(stderr(), LeaveAlternateScreen, cursor::Show)?;
        }
        Ok(())
    }

    /// Pauses the TUI by disabling raw mode, exiting alternate screen etc.
    /// Returns true if we were in raw mode, false otherwise. Used to restore to the same state later.
    ///
    /// # Errors
    ///
    /// This propagates the errors of the `disable_raw_mode` and `crossterm::execute` calls.
    pub fn pause(&mut self) -> Result<bool> {
        let in_raw_mode = crossterm::terminal::is_raw_mode_enabled().unwrap_or(false);
        if in_raw_mode {
            crossterm::terminal::disable_raw_mode()?;
        }
        self.execute_leave()?;

        Ok(in_raw_mode)
    }

    /// Resumes the TUI after a `pause()`
    /// Takes `in_raw_mode`, the boolean returned by `pause()`
    ///
    /// # Errors
    /// This propagates the errors of the `disable_raw_mode` and `crossterm::execute` calls.
    pub fn resume(&mut self, in_raw_mode: bool) -> Result<()> {
        if in_raw_mode {
            crossterm::terminal::enable_raw_mode()?;
        }
        self.execute_enter()?;
        Ok(())
    }

    /// Run a command in the foreground, temporarily handing it the terminal.
    ///
    /// This suspends skim's own input reader (via [`Tui::stop_and_join`]) so it
    /// does not compete with the child for terminal input — the cause of
    /// interactive TUIs freezing after a few keystrokes — leaves the alternate
    /// screen and raw mode, runs the command to completion, then restores skim's
    /// terminal state and restarts the reader. The child is given its own handle
    /// to the controlling terminal as stdin (see [`execute_child_stdin`]).
    pub(crate) fn run_execute(&mut self, cmd: &str, env: &[(String, String)], unset: &[String]) -> Result<()> {
        use std::io::IsTerminal as _;

        let has_tty = std::io::stderr().is_terminal();
        let mut in_raw_mode = false;

        // Stop skim's input reader and wait for it to release the terminal, so the
        // child is the only reader of keystrokes while it runs.
        self.stop_and_join();

        if has_tty {
            in_raw_mode = self.pause()?;
        }

        let mut command = crate::shell_cmd(cmd);
        super::util::apply_child_env(&mut command, env, unset);
        command.stdin(execute_child_stdin());
        let _ = command.spawn().and_then(|mut c| c.wait());

        let mut restore_result = Ok(());
        if has_tty {
            restore_result = self.resume(in_raw_mode);
        }

        // Resume skim's input reader now that the terminal is ours again.
        self.start();
        restore_result
    }

    /// Switches an inline viewport between its `--height` area and the full
    /// screen. The full screen uses the alternate screen, so the content of the
    /// original screen is not changed. Does nothing in fullscreen mode.
    ///
    /// # Errors
    ///
    /// Returns an error if the terminal cannot switch screens or be resized.
    pub fn toggle_zoom(&mut self) -> Result<()> {
        let Some(rect) = self.rect else {
            return Ok(());
        };
        let current = self.get_frame().area();
        let term_height = self.backend().size()?.height;
        // Keep the current width: ratatui clears the whole screen when a viewport gets narrower.
        let next = if self.zoomed {
            rect_with_min_height(
                Rect {
                    width: current.width,
                    ..rect
                },
                0,
                term_height,
            )
            .0
        } else {
            Rect::new(0, 0, current.width, term_height)
        };
        Backend::flush(self.backend_mut())?;
        self.switch_zoom_screen()?;
        if let Err(err) = self.resize(next).and_then(|()| Backend::flush(self.backend_mut())) {
            if self.switch_zoom_screen().is_ok() {
                let _ = self.resize(current);
            }
            return Err(err.into());
        }
        if !self.zoomed {
            self.rect = Some(Rect {
                height: rect.height,
                ..next
            });
        }
        Ok(())
    }

    fn switch_zoom_screen(&mut self) -> Result<()> {
        if self.zoomed {
            crossterm::execute!(stderr(), LeaveAlternateScreen)?;
        } else {
            crossterm::execute!(stderr(), EnterAlternateScreen)?;
        }
        self.zoomed = !self.zoomed;
        Ok(())
    }

    pub(crate) fn resize_inline(&mut self, cols: u16, rows: u16) -> Result<()> {
        if let Some(mut rect) = self.rect {
            // A resize event reports the whole window, not the saved --height area.
            rect.width = cols.saturating_sub(1);
            let next = if self.zoomed {
                Rect::new(0, 0, rect.width, rows)
            } else {
                rect_with_min_height(rect, 0, rows).0
            };
            if next != self.get_frame().area() {
                self.resize(next)?;
                if !self.zoomed {
                    self.rect = Some(Rect {
                        height: rect.height,
                        ..self.get_frame().area()
                    });
                }
            }
        }
        Ok(())
    }

    /// Set the minimum height of an inline viewport.
    ///
    /// Scrolls the terminal when there are not enough rows below the viewport's
    /// current origin.
    ///
    /// # Errors
    ///
    /// Returns an error if the terminal size cannot be read, the terminal cannot
    /// be scrolled, or the viewport cannot be resized.
    pub fn min_height(&mut self, min_height: u16) -> Result<()> {
        if self.is_fullscreen {
            return Ok(());
        }

        let Some(mut desired) = self.rect else {
            return Ok(());
        };
        desired.height = desired.height.max(min_height);
        if !self.zoomed {
            let terminal_height = self.backend().size()?.height;
            let (rect, to_scroll) = rect_with_min_height(desired, 0, terminal_height);
            if rect != self.get_frame().area() {
                if to_scroll > 0 {
                    crossterm::execute!(stderr(), crossterm::terminal::ScrollUp(to_scroll))?;
                }
                debug!("min_height: resizing TUI to {rect:?}");
                self.resize(rect)?;
            }
            desired.y = rect.y;
        }
        self.rect = Some(desired);
        Ok(())
    }
}

fn rect_with_min_height(mut rect: Rect, min_height: u16, terminal_height: u16) -> (Rect, u16) {
    rect.height = rect.height.max(min_height).min(terminal_height);
    let lowest_origin = terminal_height.saturating_sub(rect.height);
    let to_scroll = rect.y.saturating_sub(lowest_origin);
    rect.y = rect.y.saturating_sub(to_scroll);
    (rect, to_scroll)
}

impl<B: Backend> Deref for Tui<B>
where
    B::Error: Send + Sync + 'static,
{
    type Target = ratatui::Terminal<B>;

    fn deref(&self) -> &Self::Target {
        &self.terminal
    }
}

impl<B: Backend> DerefMut for Tui<B>
where
    B::Error: Send + Sync + 'static,
{
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.terminal
    }
}

impl<B: Backend> Drop for Tui<B>
where
    B::Error: Send + Sync + 'static,
{
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        let _ = self.exit();
    }
}

fn set_panic_hook() {
    PANIC_HOOK_SET.call_once(|| {
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            let _ = cleanup_terminal(false);
            #[cfg(windows)]
            super::windows::uninstall_ctrl_c_handler();
            hook(panic_info);
        }));
    });
}

/// Perform terminal cleanup: disable mouse capture, bracketed paste,
/// leave alternate screen unless `no_clear` is set, show cursor, and disable raw mode.
///
/// This is safe to call from any thread since:
/// - Escape sequences are written atomically to stderr
/// - `SetConsoleMode` (used by `disable_raw_mode`) is thread-safe on Windows
pub(crate) fn cleanup_terminal(no_clear: bool) -> std::io::Result<()> {
    if let Err(e) = crossterm::execute!(stderr(), PopKeyboardEnhancementFlags) {
        warn!("Failed to remove keyboard enhancement flags: {e}");
    }
    crossterm::execute!(stderr(), DisableMouseCapture, DisableBracketedPaste)?;
    if !no_clear {
        crossterm::execute!(stderr(), LeaveAlternateScreen)?;
    }
    crossterm::execute!(stderr(), cursor::Show)?;
    crossterm::terminal::disable_raw_mode()?;
    Ok(())
}

/// Build the stdin handle for an `execute` child process.
///
/// skim's own stdin (fd 0) is frequently a pipe carrying the item list
/// (e.g. `find | sk`), which is useless as a keyboard source for an
/// interactive child. Hand the child a fresh handle to the controlling
/// terminal instead, so programs like `ncdu` or other ncurses TUIs can read
/// the keyboard even when skim's stdin is a pipe. Falls back to inheriting
/// skim's stdin if the terminal cannot be opened.
fn execute_child_stdin() -> std::process::Stdio {
    #[cfg(unix)]
    let tty = std::fs::File::open("/dev/tty");
    #[cfg(windows)]
    let tty = std::fs::OpenOptions::new().read(true).write(true).open("CONIN$");
    tty.map_or_else(|_| Stdio::inherit(), Stdio::from)
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn fullscreen_tui() -> Tui<TestBackend> {
        // Percent(100) selects the fullscreen viewport, avoiding any TTY cursor query.
        Tui::new_with_height_and_backend(TestBackend::new(80, 24), Size::Percent(100))
            .expect("failed to build test TUI")
    }

    fn inline_tui(rect: Rect) -> Tui<TestBackend> {
        let mut tui = fullscreen_tui();
        tui.is_fullscreen = false;
        tui.rect = Some(rect);
        tui.resize(rect).expect("failed to set initial viewport");
        tui
    }

    #[test]
    fn new_with_full_height_is_fullscreen() {
        let tui = fullscreen_tui();
        assert!(tui.is_fullscreen);
        assert!(tui.enable_mouse);
    }

    #[test]
    fn repeated_exit_keeps_cursor_position_until_reentry() {
        for fullscreen in [false, true] {
            let mut tui = fullscreen_tui();
            tui.is_fullscreen = fullscreen;
            tui.no_clear = true;
            tui.execute_enter().expect("initial entry failed");
            tui.exit().expect("first exit failed");
            assert!(tui.exited);
            assert_eq!(tui.get_cursor_position().unwrap(), (0, 23).into());

            tui.set_cursor_position((7, 7)).unwrap();
            tui.exit().expect("repeated exit failed");
            assert_eq!(tui.get_cursor_position().unwrap(), (7, 7).into());

            tui.execute_enter().expect("reentry failed");
            assert!(!tui.exited);
            tui.exit().expect("exit after reentry failed");
            assert_eq!(tui.get_cursor_position().unwrap(), (0, 23).into());
        }
    }

    #[test]
    fn stop_cancels_token() {
        let tui = fullscreen_tui();
        assert!(!tui.cancellation_token.is_cancelled());
        tui.stop();
        assert!(tui.cancellation_token.is_cancelled());
    }

    #[test]
    fn cancel_is_idempotent() {
        let tui = fullscreen_tui();
        tui.cancel();
        tui.cancel();
        assert!(tui.cancellation_token.is_cancelled());
    }

    #[test]
    fn deref_exposes_terminal_frame() {
        let mut tui = fullscreen_tui();
        // Deref/DerefMut should expose the underlying ratatui terminal.
        let area = tui.get_frame().area();
        assert_eq!(area.width, 80);
        assert_eq!(area.height, 24);
    }

    #[test]
    fn entering_inline_terminal_clears_only_the_viewport() {
        for terminal_height in [24, 25, 32] {
            let rect = Rect::new(0, 5, 79, terminal_height * 40 / 100);
            let mut backend = TestBackend::new(80, terminal_height);
            let mut cell = ratatui::buffer::Cell::default();
            cell.set_symbol("G");
            backend
                .draw([(8, 4, &cell), (8, 5, &cell), (79, 5, &cell), (8, 20, &cell)].into_iter())
                .expect("failed to seed terminal content");
            let mut tui = fullscreen_tui();
            tui.is_fullscreen = false;
            tui.rect = Some(rect);
            tui.terminal = ratatui::Terminal::with_options(
                backend,
                TerminalOptions {
                    viewport: Viewport::Fixed(rect),
                },
            )
            .expect("failed to build inline terminal");
            assert_eq!(tui.backend().buffer()[(8, 5)].symbol(), "G");

            tui.min_height(10).expect("failed to apply minimum height");
            tui.execute_enter().expect("failed to enter terminal");
            tui.draw(|_| {}).expect("failed to draw empty frame");

            let buffer = tui.backend().buffer();
            assert_eq!(buffer[(8, 5)].symbol(), " ", "terminal height: {terminal_height}");
            for pos in [(8, 4), (79, 5), (8, 20)] {
                assert_eq!(buffer[pos].symbol(), "G", "outside viewport at {pos:?}");
            }
        }
    }

    #[test]
    fn min_height_resizes_and_scrolls_inline_terminal() {
        let mut tui = inline_tui(Rect::new(0, 20, 79, 4));

        tui.min_height(10).expect("failed to apply minimum height");

        assert_eq!(tui.get_frame().area(), Rect::new(0, 14, 79, 10));
        assert_eq!(tui.rect, Some(Rect::new(0, 14, 79, 10)));
    }

    #[test]
    fn toggle_zoom_switches_between_height_area_and_full_screen() {
        let rect = Rect::new(0, 10, 79, 8);
        let mut tui = inline_tui(rect);

        tui.toggle_zoom().expect("failed to zoom");
        assert!(tui.zoomed);
        assert_eq!(tui.get_frame().area(), Rect::new(0, 0, 79, 24));

        tui.toggle_zoom().expect("failed to unzoom");
        assert!(!tui.zoomed);
        assert_eq!(tui.get_frame().area(), rect);

        // Window resize notifications must not replace the saved inline height.
        tui.toggle_zoom().expect("failed to zoom again");
        tui.backend_mut().resize(90, 30);
        tui.resize_inline(90, 30).expect("failed to resize");
        assert_eq!(tui.get_frame().area(), Rect::new(0, 0, 89, 30));
        tui.toggle_zoom().expect("failed to unzoom after resize");
        tui.resize_inline(90, 30).expect("failed to resize inline");
        assert_eq!(tui.get_frame().area(), Rect::new(0, 10, 89, 8));
    }

    #[test]
    fn inline_height_recovers_after_terminal_shrink() {
        for zoomed in [false, true] {
            let mut tui = inline_tui(Rect::new(0, 10, 79, 8));
            if zoomed {
                tui.toggle_zoom().unwrap();
            }
            tui.backend_mut().resize(80, 4);
            tui.resize_inline(80, 4).unwrap();
            if zoomed {
                tui.toggle_zoom().unwrap();
            }
            assert_eq!(tui.get_frame().area().height, 4);
            tui.backend_mut().resize(80, 24);
            tui.resize_inline(80, 24).unwrap();
            assert_eq!(tui.get_frame().area().height, 8);
        }
    }

    #[test]
    fn min_height_change_while_zoomed_applies_to_restored_viewport() {
        let mut tui = inline_tui(Rect::new(0, 10, 79, 6));
        tui.toggle_zoom().unwrap();
        tui.min_height(9).unwrap();
        assert_eq!(tui.get_frame().area(), Rect::new(0, 0, 79, 24));

        tui.toggle_zoom().unwrap();
        assert_eq!(tui.get_frame().area(), Rect::new(0, 10, 79, 9));
    }

    #[test]
    fn toggle_zoom_does_nothing_in_fullscreen() {
        let mut tui = fullscreen_tui();
        tui.toggle_zoom().expect("toggle failed");
        assert!(!tui.zoomed);
    }

    #[test]
    fn min_height_keeps_origin_when_rows_are_available() {
        let rect = Rect::new(0, 5, 79, 4);
        let (rect, to_scroll) = rect_with_min_height(rect, 10, 24);

        assert_eq!(rect, Rect::new(0, 5, 79, 10));
        assert_eq!(to_scroll, 0);
    }

    #[test]
    fn min_height_scrolls_to_make_room() {
        let rect = Rect::new(0, 20, 79, 4);
        let (rect, to_scroll) = rect_with_min_height(rect, 10, 24);

        assert_eq!(rect, Rect::new(0, 14, 79, 10));
        assert_eq!(to_scroll, 6);
    }

    #[test]
    fn min_height_is_limited_to_terminal_height() {
        let rect = Rect::new(0, 20, 79, 4);
        let (rect, to_scroll) = rect_with_min_height(rect, 30, 24);

        assert_eq!(rect, Rect::new(0, 0, 79, 24));
        assert_eq!(to_scroll, 20);
    }

    #[test]
    fn existing_height_is_limited_to_terminal_height() {
        let rect = Rect::new(0, 0, 79, 30);
        let (rect, to_scroll) = rect_with_min_height(rect, 10, 24);

        assert_eq!(rect, Rect::new(0, 0, 79, 24));
        assert_eq!(to_scroll, 0);
    }
}
