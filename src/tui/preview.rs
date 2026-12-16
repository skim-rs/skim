use ansi_to_tui::IntoText;
use eyre::{Result, eyre};
use portable_pty::{PtyPair, PtySize, native_pty_system};
use ratatui::layout::Alignment;
use ratatui::prelude::Backend;
use ratatui::style::Stylize;
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Widget};
#[cfg(feature = "image")]
use ratatui_image::picker::Picker;
#[cfg(feature = "image")]
use ratatui_image::protocol::Protocol as ImageProtocol;

use std::env;
use std::io::{self, Cursor, Read, Write};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::preview_terminal::PreviewTerminal;
use super::statusline::spinner_char;
use super::util::{find_csi_end, find_osc_end, handle_csi_query, handle_osc_query};
use super::widget::{SkimRender, SkimWidget};
use super::{BorderType, Direction, Event, Tui};

use crate::theme::ColorTheme;
use crate::{SkimItem, SkimOptions};

// PreviewCallback for ratatui - returns Vec<String> instead of AnsiString
pub type PreviewCallbackFn = dyn Fn(Vec<Arc<dyn SkimItem>>) -> Vec<String> + Send + Sync + 'static;
type StreamingCallbackFn = dyn Fn(Option<Arc<dyn SkimItem>>, Vec<Arc<dyn SkimItem>>, Box<dyn Write + Send>) -> Result<()>
    + Send
    + Sync
    + 'static;

struct PreviewWriter(mpsc::SyncSender<Vec<u8>>);

impl Write for PreviewWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let len = bytes.len().min(8192);
        if len > 0 {
            self.0
                .send(bytes[..len].to_vec())
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        }
        Ok(len)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct PreviewReader {
    receiver: mpsc::Receiver<Vec<u8>>,
    pending: Cursor<Vec<u8>>,
    cancelled: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
}

impl Read for PreviewReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        while !self.cancelled.load(Ordering::Acquire) {
            let len = self.pending.read(bytes)?;
            if len > 0 {
                return Ok(len);
            }
            match self.receiver.recv_timeout(Duration::from_millis(16)) {
                Ok(chunk) => self.pending = Cursor::new(chunk),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        Ok(0)
    }
}

fn callback_reader(
    callback: Arc<StreamingCallbackFn>,
    items: Vec<Arc<dyn SkimItem>>,
    current: Option<Arc<dyn SkimItem>>,
    cancelled: Arc<AtomicBool>,
) -> PreviewReader {
    let (sender, receiver) = mpsc::sync_channel(1);
    let error = Arc::new(Mutex::new(None));
    let callback_error = error.clone();
    std::thread::spawn(move || {
        if let Err(error) = callback(current, items, Box::new(PreviewWriter(sender.clone()))) {
            *callback_error.lock().unwrap() = Some(format!("Preview failed: {error:#}"));
        }
        // Keep the channel open until the callback result is available.
        drop(sender);
    });
    PreviewReader {
        receiver,
        pending: Cursor::new(Vec::new()),
        cancelled,
        error,
    }
}
const PREVIEW_MAX_BYTES: usize = 1024 * 1024;
const VT_SCROLLBACK: usize = 100_000;
type PlainChild = Arc<Mutex<Option<Child>>>;

fn read_bounded(mut reader: impl Read) -> Vec<u8> {
    read_bounded_with_updates(&mut reader, |_| {})
}

fn read_bounded_with_updates(reader: impl Read, update: impl FnMut(&[u8])) -> Vec<u8> {
    read_bounded_with_interval(reader, Duration::from_millis(16), update)
}

fn read_bounded_with_interval(mut reader: impl Read, interval: Duration, mut update: impl FnMut(&[u8])) -> Vec<u8> {
    let mut output = Vec::with_capacity(PREVIEW_MAX_BYTES);
    let mut buffer = [0; 8192];
    let mut last_update = None;
    let mut published_len = 0;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let retained = PREVIEW_MAX_BYTES.saturating_sub(output.len()).min(read);
                output.extend_from_slice(&buffer[..retained]);

                let update_due = last_update.is_none_or(|last: Instant| last.elapsed() >= interval);
                if retained > 0 && (update_due || output.len() == PREVIEW_MAX_BYTES) {
                    update(&output);
                    published_len = output.len();
                    last_update = Some(Instant::now());
                }
            }
        }
    }
    if output.len() != published_len {
        update(&output);
    }
    output
}

fn update_plain_content(content: &RwLock<PreviewContent>, cancelled: &AtomicBool, output: &[u8]) {
    let Ok(text) = output.to_vec().into_text() else {
        return;
    };
    if let Ok(mut content) = content.write()
        && !cancelled.load(Ordering::Acquire)
    {
        *content = PreviewContent::Text(text);
    }
}

fn terminate_plain_child(child: &PlainChild) {
    let Ok(mut guard) = child.lock() else {
        return;
    };
    let Some(child) = guard.as_mut() else {
        return;
    };

    #[cfg(unix)]
    if let Ok(process_group) = i32::try_from(child.id()) {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;

        let _ = killpg(Pid::from_raw(process_group), Signal::SIGKILL);
    }

    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let _ = child.kill();
}

/// Preview content options
pub(crate) enum PreviewContent {
    /// Simple text content (for non-PTY previews and callbacks)
    Text(Text<'static>),
    /// Terminal screen (for PTY previews with cursor positioning)
    Terminal(Arc<RwLock<PreviewTerminal>>),
    /// Image
    #[cfg(feature = "image")]
    Image {
        source: image::DynamicImage,
        protocol: Option<ImageProtocol>,
        size: ratatui::layout::Size,
    },
}

impl Default for PreviewContent {
    fn default() -> Self {
        PreviewContent::Text(Text::default())
    }
}

/// Callback function for generating preview content
#[derive(Clone)]
pub struct PreviewCallback {
    inner: Arc<PreviewCallbackFn>,
    streaming: Arc<StreamingCallbackFn>,
}

impl PreviewCallback {
    /// Create a callback that writes preview bytes from a worker thread.
    ///
    /// Output is interpreted as ANSI text as it arrives, or as terminal output
    /// when `preview_window.pty` is enabled. Terminal mode starts with New Line Mode
    /// enabled, so `\n` also resets the column; write `ESC[20l` to disable it.
    /// In text mode, only the first 1 MiB is retained; terminal mode uses bounded
    /// scrollback instead. The writer
    /// returns `BrokenPipe` when the preview is cancelled. Wrap it in `BufWriter`
    /// if needed; flush the buffer to publish output before the callback ends.
    /// The first argument is the item under the cursor, independent of the
    /// selected items. It is `None` when the list is empty. Calls through `Deref`
    /// also pass `None`, since no cursor is available, and wait for complete output.
    /// Return `Ok(())` on success. On failure, the error replaces the preview output.
    /// Errors from cancelled previews are discarded.
    pub fn streaming<F>(func: F) -> Self
    where
        F: Fn(Option<Arc<dyn SkimItem>>, Vec<Arc<dyn SkimItem>>, Box<dyn Write + Send>) -> Result<()>
            + Send
            + Sync
            + 'static,
    {
        let streaming: Arc<StreamingCallbackFn> = Arc::new(func);
        let callback = streaming.clone();
        Self {
            inner: Arc::new(move |items| {
                let reader = callback_reader(callback.clone(), items, None, Arc::new(AtomicBool::new(false)));
                let error = reader.error.clone();
                let output = read_bounded(reader);
                if let Ok(mut lock) = error.lock()
                    && let Some(msg) = lock.take()
                {
                    return vec![msg];
                }
                vec![String::from_utf8_lossy(&output).into_owned()]
            }),
            streaming,
        }
    }
}

impl<F> From<F> for PreviewCallback
where
    F: Fn(Vec<Arc<dyn SkimItem>>) -> Vec<String> + Send + Sync + 'static,
{
    fn from(func: F) -> Self {
        let inner: Arc<PreviewCallbackFn> = Arc::new(func);
        let callback = inner.clone();
        Self {
            inner,
            streaming: Arc::new(move |_, items, mut writer| {
                writer.write_all(callback(items).join("\n").as_bytes())?;
                Ok(())
            }),
        }
    }
}

impl std::ops::Deref for PreviewCallback {
    type Target = dyn Fn(Vec<Arc<dyn SkimItem>>) -> Vec<String> + Send + Sync + 'static;

    fn deref(&self) -> &Self::Target {
        &*self.inner
    }
}

pub struct Preview {
    pub(crate) content: Arc<RwLock<PreviewContent>>,
    pub cmd: String,
    pub rows: u16,
    pub cols: u16,
    pub scroll_y: usize,
    pub scroll_x: usize,
    pub thread_handle: Option<JoinHandle<()>>,
    /// Channel to signal thread interruption
    interrupt_tx: Option<mpsc::Sender<()>>,
    plain_child: Option<PlainChild>,
    plain_cancelled: Option<Arc<AtomicBool>>,
    pub theme: Arc<ColorTheme>,
    /// Border type
    pub border: BorderType,
    pub direction: Direction,
    pub wrap: bool,
    pty: Option<PtyPair>,
    pty_child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
    #[cfg(feature = "image")]
    image: bool,
    #[cfg(feature = "image")]
    image_picker: Option<Picker>,
    pub total_lines: usize,
    loading: bool,
    spinner_start: Instant,
    /// Spinner frames (`--spinner`)
    spinner: String,
    /// Border label (`--preview-label`)
    label: Option<String>,
}

impl Default for Preview {
    fn default() -> Self {
        Self::default_inner()
    }
}

impl Preview {
    #[cfg(feature = "image")]
    fn image_protocol(
        picker: Option<&Picker>,
        source: image::DynamicImage,
        size: ratatui::layout::Size,
    ) -> std::result::Result<ImageProtocol, ratatui_image::errors::Errors> {
        let fallback;
        let picker = if let Some(picker) = picker {
            picker
        } else {
            fallback = Picker::halfblocks();
            &fallback
        };

        let font_size = picker.font_size();
        let max_pixel_width = u128::from(size.width) * u128::from(font_size.width);
        let max_pixel_height = u128::from(size.height) * u128::from(font_size.height);
        let image_width = u128::from(source.width());
        let image_height = u128::from(source.height());

        let size = if image_height * max_pixel_width <= max_pixel_height * image_width {
            let pixel_height = image_height * max_pixel_width / image_width;
            let height = pixel_height.div_ceil(u128::from(font_size.height));

            ratatui::layout::Size::new(size.width, u16::try_from(height).unwrap_or(u16::MAX).max(1))
        } else {
            let pixel_width = image_width * max_pixel_height / image_height;
            let width = pixel_width.div_ceil(u128::from(font_size.width));

            ratatui::layout::Size::new(u16::try_from(width).unwrap_or(u16::MAX).max(1), size.height)
        };

        picker.new_protocol(source, size, ratatui_image::Resize::Scale(None))
    }

    #[cfg(feature = "image")]
    pub(crate) fn set_image_picker(&mut self, picker: Option<Picker>) {
        self.image_picker = picker;
    }

    /// Convert a Size value to an actual offset based on preview dimensions
    fn size_to_offset(&self, size: super::Size, is_vertical: bool) -> usize {
        let dimension = if is_vertical { self.rows } else { self.cols };
        match size {
            super::Size::Fixed(n) => usize::from(n),
            super::Size::Percent(p) => usize::from(dimension) * usize::from(p) / 100,
            super::Size::Neg(n) => usize::from(dimension.saturating_sub(n)),
        }
    }

    fn init_pty(&mut self) {
        let pty_system = native_pty_system();
        let cols = if self.wrap { self.cols } else { 1024 };
        let pair = pty_system.openpty(PtySize {
            rows: self.rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        match pair {
            Ok(p) => self.pty = Some(p),
            Err(e) => warn!("failed to init preview pty: {e:?}"),
        }
    }

    /// Filter out terminal query sequences from the output and respond to them.
    /// This prevents programs like delta from waiting for responses and timing out.
    /// Returns the filtered output with query sequences removed.
    fn filter_and_respond_to_queries(data: &[u8], writer: &mut Box<dyn std::io::Write + Send>) -> Vec<u8> {
        let mut result = Vec::new();
        let mut i = 0;

        while i < data.len() {
            if data[i] == b'\x1b' && i + 1 < data.len() {
                match data[i + 1] {
                    b']' => {
                        // OSC sequences: ESC ] ... ST (where ST is ESC \ or BEL)
                        if let Some(end) = find_osc_end(&data[i..]) {
                            let seq = &data[i..i + end];
                            handle_osc_query(seq, writer);
                            i += end;
                            continue;
                        }
                    }
                    b'[' => {
                        // CSI sequences: ESC [ ... final_byte
                        if let Some(end) = find_csi_end(&data[i..]) {
                            let seq = &data[i..i + end];
                            if handle_csi_query(seq, writer) {
                                // It was a query, filter it out
                                i += end;
                                continue;
                            }
                            // Not a query, keep it in output
                        }
                    }
                    _ => {}
                }
            }
            result.push(data[i]);
            i += 1;
        }

        result
    }

    pub fn content(&mut self, content: &[u8]) -> Result<()> {
        let text = content.to_owned().into_text()?;
        self.kill();
        let Ok(mut content) = self.content.write() else {
            return Err(eyre::eyre!("Failed to acquire content for writing"));
        };
        self.total_lines = text.lines.len();
        *content = PreviewContent::Text(text);
        self.scroll_y = 0;
        self.scroll_x = 0;
        self.loading = false;
        Ok(())
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.loading
    }

    pub(crate) fn mark_ready(&mut self) {
        self.loading = false;
    }

    pub fn content_with_position(&mut self, content: &[u8], position: crate::PreviewPosition) -> Result<()> {
        self.content(content).map(|()| {
            // Apply position offsets
            let v_scroll = self.size_to_offset(position.v_scroll, true);
            let v_offset = self.size_to_offset(position.v_offset, true);
            self.scroll_y = v_scroll.saturating_add(v_offset);

            let h_scroll = self.size_to_offset(position.h_scroll, false);
            let h_offset = self.size_to_offset(position.h_offset, false);
            self.scroll_x = h_scroll.saturating_add(h_offset);
        })
    }

    pub fn scroll_up(&mut self, lines: u16) {
        self.scroll_y = self.scroll_y.saturating_sub(usize::from(lines));
    }

    pub fn scroll_down(&mut self, lines: u16) {
        trace!(
            "scrolling down by {lines} lines, ({} total, {} rows)",
            self.total_lines, self.rows
        );
        if self.total_lines > 0 {
            self.scroll_y = self.scroll_y.saturating_add(usize::from(lines)).min(
                self.total_lines
                    .saturating_sub(usize::from(self.rows.saturating_sub(1))),
            );
        } else {
            // We might not have the actual total_lines value
            self.scroll_y = self.scroll_y.saturating_add(usize::from(lines));
        }
    }

    pub fn scroll_left(&mut self, cols: u16) {
        self.scroll_x = self.scroll_x.saturating_sub(usize::from(cols));
    }

    pub fn scroll_right(&mut self, cols: u16) {
        self.scroll_x = self.scroll_x.saturating_add(usize::from(cols));
    }

    pub fn set_offset(&mut self, offset: u16) {
        self.scroll_y = usize::from(offset.saturating_sub(1)); // -1 because line numbers are 1-indexed
    }

    pub fn page_up(&mut self) {
        let page_size = self.rows.saturating_sub(2); // Account for borders
        self.scroll_up(page_size);
    }

    pub fn page_down(&mut self) {
        let page_size = self.rows.saturating_sub(2); // Account for borders
        self.scroll_down(page_size);
    }
    /// Kill the preview child process and interrupt the reader thread.
    pub fn kill(&mut self) {
        if let Some(cancelled) = self.plain_cancelled.take() {
            cancelled.store(true, Ordering::Release);
        }

        if let Some(tx) = self.interrupt_tx.take() {
            let _ = tx.send(());
        }

        if let Some(child) = self.plain_child.take() {
            trace!("killing plain preview child process group");
            terminate_plain_child(&child);
        }

        if let Some(mut child) = self.pty_child.take() {
            trace!("killing pty child process");
            match child.try_wait() {
                Ok(Some(status)) => {
                    trace!("child already exited with status: {status:?}");
                }
                Ok(None) => {
                    trace!("child still running, sending kill signal");
                    if let Err(e) = child.kill() {
                        trace!("failed to kill pty child: {e:?}");
                    }
                }
                Err(e) => {
                    debug!("error checking child status: {e:?}");
                    let _ = child.kill();
                }
            }
        }
    }

    pub(crate) fn spawn_callback<B: Backend>(
        &mut self,
        tui: &mut Tui<B>,
        callback: &PreviewCallback,
        pty: bool,
        items: Vec<Arc<dyn SkimItem>>,
        current: Option<Arc<dyn SkimItem>>,
    ) where
        B::Error: Send + Sync + 'static,
    {
        self.kill();
        self.scroll_y = 0;
        self.scroll_x = 0;
        self.loading = true;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.plain_cancelled = Some(cancelled.clone());
        let mut reader = callback_reader(callback.streaming.clone(), items, current, cancelled.clone());
        let error = reader.error.clone();
        let content = self.content.clone();
        let parser = pty.then(|| {
            let cols = if self.wrap { self.cols.max(1) } else { 1024 };
            let mut parser = PreviewTerminal::new(self.rows, cols, VT_SCROLLBACK);
            parser.process(b"\x1b[20h");
            let parser = Arc::new(RwLock::new(parser));
            if let Ok(mut content) = content.write() {
                *content = PreviewContent::Terminal(parser.clone());
            }
            parser
        });
        let event_tx = tui.event_tx.clone();
        self.thread_handle = Some(std::thread::spawn(move || {
            if let Some(parser) = parser {
                let mut buffer = [0; 8192];
                while let Ok(size) = reader.read(&mut buffer) {
                    if size == 0 || cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(mut parser) = parser.write() {
                        parser.process(&buffer[..size]);
                    }
                }
                if let Ok(mut parser) = parser.write() {
                    parser.finish();
                }
            } else {
                let output = read_bounded_with_interval(reader, Duration::ZERO, |output| {
                    update_plain_content(&content, &cancelled, output);
                });
                if output.is_empty() {
                    update_plain_content(&content, &cancelled, &output);
                }
            }
            if !cancelled.load(Ordering::Acquire) {
                if let Some(error) = error.lock().unwrap().take()
                    && let Ok(mut content) = content.write()
                {
                    *content = PreviewContent::Text(Text::raw(error));
                }
                let _ = event_tx.blocking_send(Event::PreviewReady.into());
            }
        }));
    }

    #[allow(clippy::too_many_lines)]
    pub fn spawn<B: Backend>(
        &mut self,
        tui: &mut Tui<B>,
        cmd: &str,
        env: &[(String, String)],
        unset: &[String],
    ) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        self.kill();
        self.cmd = cmd.to_string();
        self.loading = true;

        // Reset scroll position and manual_scroll flag for new preview
        self.scroll_y = 0;
        self.scroll_x = 0;

        let event_tx_clone = tui.event_tx.clone();
        let content = self.content.clone();

        #[cfg(feature = "image")]
        if self.image {
            let cmd = self.cmd.clone();

            let (interrupt_tx, interrupt_rx) = mpsc::channel();
            self.interrupt_tx = Some(interrupt_tx);

            self.thread_handle = Some(std::thread::spawn(move || {
                let res: PreviewContent;
                if let Ok(Ok(decoded)) = image::ImageReader::open(&cmd).map(image::ImageReader::decode) {
                    res = PreviewContent::Image {
                        source: decoded,
                        protocol: None,
                        size: ratatui::layout::Size::default(),
                    };
                } else {
                    res = PreviewContent::Text(Text::raw(format!("Failed to open {cmd} as image")));
                }

                if interrupt_rx.try_recv().is_ok() {
                    trace!("interrupt signal received, exiting");
                    return;
                }

                if let Ok(mut c) = content.write() {
                    *c = res;
                    let _ = event_tx_clone.blocking_send(Event::PreviewReady.into());
                }
            }));

            return Ok(());
        }

        if let Some(pty) = self.pty.take() {
            // Ensure the PTY has the correct display dimensions before spawning.
            // init_pty() creates PTYs with 1024 cols for non-wrap mode (for the terminal's
            // horizontal scrolling), but the child process needs to see the actual display size.
            // render() only resizes when the area changes, so if spawn() is called twice at the
            // same area size, the second PTY would still have 1024 cols.
            if self.rows > 0 && self.cols > 0 {
                let _ = pty.master.resize(PtySize {
                    rows: self.rows,
                    cols: self.cols,
                    pixel_width: 0,
                    pixel_height: 0,
                });
            }
            trace!(
                "spawning preview cmd {cmd} in pty (rows={}, cols={})",
                self.rows, self.cols
            );
            self.init_pty();
            trace!("initialized pty");
            // no PTY on windows, we can keep sh
            let mut shell_cmd = portable_pty::CommandBuilder::new("/bin/sh");
            shell_cmd.env("ROWS", self.rows.to_string());
            shell_cmd.env("COLUMNS", self.cols.to_string());
            shell_cmd.env("PAGER", "");
            for name in unset {
                shell_cmd.env_remove(name);
            }
            for (key, value) in env {
                shell_cmd.env(key, value);
            }
            shell_cmd.arg("-c");
            if let Ok(cwd) = env::current_dir() {
                shell_cmd.cwd(cwd);
            }
            shell_cmd.arg(cmd);
            self.pty_child = Some(pty.slave.spawn_command(shell_cmd).map_err(|e| {
                warn!("{:#?}", e.backtrace());
                eyre!(Box::<dyn std::error::Error + Send + Sync + 'static>::from(e))
            })?);

            let mut reader = pty
                .master
                .try_clone_reader()
                .map_err(|e| eyre!(Box::<dyn std::error::Error + Send + Sync + 'static>::from(e)))?;

            // Get a writer to respond to terminal queries
            let mut esc_writer = pty
                .master
                .take_writer()
                .map_err(|e| eyre!(Box::<dyn std::error::Error + Send + Sync + 'static>::from(e)))?;

            let (interrupt_tx, interrupt_rx) = mpsc::channel();
            self.interrupt_tx = Some(interrupt_tx);

            // Create avt terminal for PTY output with bounded scrollback
            let cols = if self.wrap { self.cols } else { 1024 };
            let parser = Arc::new(RwLock::new(PreviewTerminal::new(self.rows, cols, VT_SCROLLBACK)));

            // Update content to use the parser
            if let Ok(mut c) = content.write() {
                *c = PreviewContent::Terminal(parser.clone());
            }

            self.thread_handle = Some(std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let mut unprocessed_buf = Vec::new();

                trace!("preview reader thread started");

                loop {
                    if interrupt_rx.try_recv().is_ok() {
                        trace!("interrupt signal received, exiting");
                        return;
                    }

                    match reader.read(&mut buf) {
                        Ok(0) => {
                            trace!("reached EOF");
                            break;
                        }
                        Ok(size) => {
                            trace!("read {size} bytes");
                            unprocessed_buf.extend_from_slice(&buf[..size]);

                            // Filter out terminal query sequences and respond to them
                            // This prevents programs like delta from waiting for responses
                            let filtered = Self::filter_and_respond_to_queries(&unprocessed_buf, &mut esc_writer);

                            if let Ok(mut parser_guard) = parser.write() {
                                parser_guard.process(&filtered);
                            }

                            // Clear the processed portion of the buffer
                            unprocessed_buf.clear();

                            // Check interrupt after processing
                            if interrupt_rx.try_recv().is_ok() {
                                trace!("interrupt signal received during read block, exiting");
                                return;
                            }
                        }
                        Err(e) => {
                            trace!("read error {e:?}");
                            break;
                        }
                    }
                }

                if let Ok(mut parser) = parser.write() {
                    parser.finish();
                }

                // Last check, I promise
                if interrupt_rx.try_recv().is_ok() {
                    trace!("interrupt signal received, exiting");
                    return;
                }

                trace!("read complete");
                let _ = event_tx_clone.blocking_send(Event::PreviewReady.into());
            }));
        } else {
            trace!("spawning preview cmd {cmd}");
            let mut shell_cmd = crate::shell_cmd(cmd);
            crate::tui::util::apply_child_env(&mut shell_cmd, env, unset);
            shell_cmd
                .env("ROWS", self.rows.to_string())
                .env("COLUMNS", self.cols.to_string())
                .env("PAGER", "")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if let Ok(cwd) = env::current_dir() {
                shell_cmd.current_dir(cwd);
            }
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt as _;
                shell_cmd.process_group(0);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt as _;
                const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
                shell_cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
            }

            let (interrupt_tx, interrupt_rx) = mpsc::channel();
            self.interrupt_tx = Some(interrupt_tx);
            let cancelled = Arc::new(AtomicBool::new(false));
            self.plain_cancelled = Some(cancelled.clone());

            let mut child = match shell_cmd.spawn() {
                Ok(child) => child,
                Err(error) => {
                    log::info!("Shell cmd in error: {error:?}");
                    let _ = event_tx_clone.blocking_send(Event::PreviewReady.into());
                    return Ok(());
                }
            };
            let stdout = child.stdout.take().expect("stdout was configured as piped");
            let stderr = child.stderr.take().expect("stderr was configured as piped");
            let child = Arc::new(Mutex::new(Some(child)));
            self.plain_child = Some(child.clone());

            self.thread_handle = Some(std::thread::spawn(move || {
                let streaming_content = content.clone();
                let streaming_cancelled = cancelled.clone();
                let stdout_reader = std::thread::spawn(move || {
                    read_bounded_with_updates(stdout, |output| {
                        update_plain_content(&streaming_content, &streaming_cancelled, output);
                    })
                });
                let stderr_reader = std::thread::spawn(move || read_bounded(stderr));

                let status = loop {
                    match interrupt_rx.recv_timeout(Duration::from_millis(10)) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            terminate_plain_child(&child);
                            break None;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }

                    let wait_result = match child.lock() {
                        Ok(mut guard) => guard.as_mut().map(Child::try_wait),
                        Err(_) => break None,
                    };
                    match wait_result {
                        Some(Ok(Some(status))) => break Some(status),
                        Some(Ok(None)) => {}
                        Some(Err(error)) => {
                            log::info!("Failed to wait for preview command: {error:?}");
                            break None;
                        }
                        None => break None,
                    }
                };

                // A shell can exit while a background descendant still owns the pipes.
                // Terminate the whole process group before joining the drain threads.
                terminate_plain_child(&child);
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                if let Ok(mut guard) = child.lock()
                    && let Some(mut child) = guard.take()
                    && status.is_none()
                {
                    let _ = child.wait();
                }

                let Some(status) = status else {
                    return;
                };
                if let Ok(mut c) = content.write()
                    && !cancelled.load(Ordering::Acquire)
                {
                    let output = if status.success() { stdout } else { stderr };
                    *c = PreviewContent::Text(output.into_text().unwrap_or_default());
                }

                if !cancelled.load(Ordering::Acquire) {
                    trace!("sending ready ping");
                    let _ = event_tx_clone.blocking_send(Event::PreviewReady.into());
                }
            }));
        }
        Ok(())
    }

    fn render_text(
        &self,
        mut outer: Block,
        area: ratatui::layout::Rect,
        buf: &mut ratatui::prelude::Buffer,
        text: &Text,
    ) -> usize {
        // Calculate total lines in content
        let total_lines = text.lines.len();

        // Ratatui terminal coordinates are u16. Saturate previews that exceed that range.
        let scroll_y = u16::try_from(self.scroll_y).unwrap_or(u16::MAX);
        let scroll_x = u16::try_from(self.scroll_x).unwrap_or(u16::MAX);
        let mut paragraph = Paragraph::new(text.clone()).scroll((scroll_y, scroll_x));

        // Enable wrapping if wrap is true
        if self.wrap {
            paragraph = paragraph.wrap(ratatui::widgets::Wrap { trim: false });
        }

        // Add scroll position indicator at top-right if scrolled
        if self.scroll_y > 0 && total_lines > 0 {
            let current_line = self.scroll_y.saturating_add(1); // Display line numbers are 1-indexed.
            let title = format!("{current_line}/{total_lines}");

            outer = outer.title_top(Line::from(title).alignment(Alignment::Right).reversed());
        }

        paragraph = paragraph.block(outer);
        paragraph.render(area, buf);
        total_lines
    }

    fn render_pty(
        &self,
        mut outer: Block,
        area: ratatui::layout::Rect,
        buf: &mut ratatui::prelude::Buffer,
        parser: &RwLock<PreviewTerminal>,
    ) -> usize {
        let Ok(terminal) = parser.try_read() else {
            return self.total_lines;
        };
        let total_lines = terminal.total_lines();
        if self.scroll_y > 0 && total_lines > 0 {
            let title = format!("{}/{}", self.scroll_y + 1, total_lines);
            outer = outer.title_top(Line::from(title).alignment(Alignment::Right).reversed());
        }
        let inner = outer.inner(area);
        outer.render(area, buf);
        terminal.render(inner, buf, self.scroll_y, self.scroll_x);
        total_lines
    }
    #[cfg(feature = "image")]
    fn render_image(
        &self,
        mut outer: Block,
        area: ratatui::layout::Rect,
        buf: &mut ratatui::prelude::Buffer,
        source: &image::DynamicImage,
        protocol: &mut Option<ImageProtocol>,
        size: &mut ratatui::layout::Size,
    ) {
        let title = format!("{}x{}", source.width(), source.height());
        outer = outer.title_top(Line::from(title).alignment(Alignment::Right).reversed());

        let inner = outer.inner(area);
        outer.render(area, buf);
        let image_size = ratatui::layout::Size::new(inner.width, inner.height);
        if image_size.width > 0 && image_size.height > 0 && (protocol.is_none() || *size != image_size) {
            match Self::image_protocol(self.image_picker.as_ref(), source.clone(), image_size) {
                Ok(new_protocol) => {
                    *protocol = Some(new_protocol);
                    *size = image_size;
                }
                Err(err) => {
                    warn!("failed to render image preview: {err:?}");
                }
            }
        }
        if let Some(protocol) = protocol {
            let image = ratatui_image::Image::new(protocol).allow_clipping(true);
            image.render(inner, buf);
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(pty) = self.pty.take() {
            let w = pty.master.take_writer();
            drop(w);
        }
        self.kill();
    }
}

impl SkimWidget for Preview {
    fn from_options(options: &SkimOptions, theme: Arc<ColorTheme>) -> Self {
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut res = Self {
            theme,
            border: options.border,
            direction: options.preview_window.direction,
            wrap: options.preview_window.wrap,
            content: Arc::new(RwLock::new(PreviewContent::default())),
            cmd: Default::default(),
            rows: 0,
            cols: 0,
            scroll_y: 0,
            scroll_x: 0,
            thread_handle: None,
            interrupt_tx: None,
            plain_child: None,
            plain_cancelled: None,
            pty: None,
            pty_child: None,
            #[cfg(feature = "image")]
            image: options.image.is_some(),
            #[cfg(feature = "image")]
            image_picker: options.image_picker.clone(),
            total_lines: 0,
            loading: false,
            spinner_start: Instant::now(),
            spinner: options.spinner.clone(),
            label: options.preview_label.clone(),
        };
        #[cfg(target_os = "linux")]
        if options.preview_window.pty {
            res.init_pty();
        }
        res
    }

    fn render(&mut self, area: ratatui::prelude::Rect, buf: &mut ratatui::prelude::Buffer) -> SkimRender {
        if self.rows != area.height || self.cols != area.width {
            self.rows = area.height;
            self.cols = area.width;
            self.pty.as_ref().map(|p| {
                p.master.resize(PtySize {
                    rows: self.rows,
                    cols: self.cols,
                    ..Default::default()
                })
            });
        }
        let Ok(mut content) = self.content.try_write() else {
            return SkimRender::default();
        };

        let mut block = Block::new().style(self.theme.normal).border_style(self.theme.border);

        // Add borders based on direction and border setting
        if let Some(border_type) = self.border.into_ratatui() {
            block = block.borders(Borders::ALL).border_type(border_type);
        } else {
            // No border on preview itself - separator will be drawn between areas
            match self.direction {
                Direction::Up => block = block.borders(Borders::BOTTOM),
                Direction::Down => block = block.borders(Borders::TOP),
                Direction::Left => block = block.borders(Borders::RIGHT),
                Direction::Right => block = block.borders(Borders::LEFT),
            }
        }

        if let Some(label) = &self.label {
            block = block.title(label.as_str());
        }

        Clear.render(area, buf);
        let spinner_area = block.inner(area);

        match &mut *content {
            PreviewContent::Text(text) => self.total_lines = self.render_text(block, area, buf, text),
            PreviewContent::Terminal(parser) => self.total_lines = self.render_pty(block, area, buf, parser.as_ref()),
            #[cfg(feature = "image")]
            PreviewContent::Image { source, protocol, size } => {
                self.render_image(block, area, buf, source, protocol, size);
            }
        }

        if self.loading
            && spinner_area.height > 0
            && let Some(frame) = spinner_char(self.spinner_start, &self.spinner)
        {
            let mut utf8 = [0; 4];
            let frame: &str = frame.encode_utf8(&mut utf8);
            if let Ok(width) = u16::try_from(ratatui::text::Span::raw(frame).width())
                && (1..=spinner_area.width).contains(&width)
            {
                buf.set_string(
                    spinner_area.right() - width,
                    spinner_area.bottom() - 1,
                    frame,
                    self.theme.spinner,
                );
            }
        }

        SkimRender::default()
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;
