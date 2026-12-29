use std::process::Stdio;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::helper::item::{DefaultSkimItem, strip_ansi_text};
use crate::item::{ItemPool, MatchEntry, MatchedItem};
use crate::matcher::{Matcher, MatcherControl, MergeStrategy};
use crate::prelude::ExactOrFuzzyEngineFactory;
use crate::tui::input::StatusInfo;
use crate::tui::layout::{AppLayout, LayoutTemplate};
use crate::tui::options::TuiLayout;
use crate::tui::statusline::InfoDisplay;
use crate::tui::widget::SkimWidget;
use crate::tui::{SkimRender, TICK_RATE};
use crate::{ItemPreview, PreviewContext, Rank, SkimItem, SkimOptions, util};

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

use super::actions::Action;
use super::event::ChildEnv;
use super::header::Header;
use super::item_list::ItemList;
use super::{Event, EventGuard, QueuedEvent, Tui, input, preview};
use crate::binds::SkimEvent;
use crate::thread_pool::{self, ThreadPool};
use crossterm::event::{KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use eyre::{Result, bail};
use input::Input;
use preview::Preview;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode::Char;
use ratatui::layout::Rect;
use ratatui::prelude::Backend;
use ratatui::widgets::Widget;
use std::sync::LazyLock;

static NUM_THREADS: LazyLock<usize> = LazyLock::new(|| {
    std::thread::available_parallelism()
        .ok()
        .map_or(0, std::num::NonZero::get)
});

const MATCHER_DEBOUNCE_MS: u128 = 200;
/// Largest value skim exports to child processes. Mirrors fzf's 64 KiB cap on
/// `FZF_CURRENT_ITEM`: a bigger value could exceed the environment size limit
/// and break every child command.
const MAX_ENV_VALUE_BYTES: usize = 64 * 1024;

const HIDE_GRACE_MS: u128 = 500;
const DOUBLE_CLICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);

/// Application state for skim's TUI
#[allow(clippy::struct_excessive_bools)]
pub struct App {
    /// Pool of items to be filtered
    pub item_pool: Arc<ItemPool>,
    /// Thread pool used by the matcher (⌊2N/3⌋ threads).
    pub matcher_pool: Arc<ThreadPool>,
    /// Thread pool used by the reader pipeline (⌈N/3⌉ threads).
    pub reader_pool: Arc<ThreadPool>,
    /// Whether the application should quit
    pub should_quit: bool,
    /// The terminating action, including one dispatched inside a follow-up or conditional chain.
    pub(crate) final_action: Option<Action>,
    /// Name of the last action performed, exported as `SKIM_ACTION`/`FZF_ACTION`.
    pub(crate) last_action: Option<String>,
    /// Name of the last real key pressed, exported as `SKIM_KEY`/`FZF_KEY`.
    pub(crate) last_key: Option<String>,

    /// Current cursor position (x, y)
    pub cursor_pos: (u16, u16),
    /// The area skim draws into, recorded on every render so child processes
    /// can be told the current terminal size (see [`Self::child_env`]).
    pub(crate) term_area: Rect,
    /// Control handle for the matcher thread
    pub matcher_control: MatcherControl,
    /// The matcher for filtering items
    pub matcher: Matcher,
    /// Register for yank/paste operations
    pub yank_register: String,
    /// Last time the matcher was restarted
    pub last_matcher_restart: std::time::Instant,
    /// Whether a matcher restart is pending
    pub pending_matcher_restart: bool,
    /// Query of the results in the item list (of the last full matcher run),
    /// `None` when the list was cleared
    matched_query: Option<String>,
    /// Whether or not we need a render on the next heartbeat
    pub needs_render: Arc<AtomicBool>,
    /// Time of the last render
    pub last_render_timer: std::time::Instant,

    /// Input field widget
    pub input: Input,
    /// Preview pane widget
    pub preview: Preview,
    /// Header widget
    pub header: Header,
    /// Item list widget
    pub item_list: ItemList,
    /// Color theme
    pub theme: Arc<crate::theme::ColorTheme>,

    /// Timer for tracking matcher activity
    pub matcher_timer: std::time::Instant,

    /// Last time spinner visibility changed
    pub spinner_last_change: std::time::Instant,
    /// Whether to show the spinner (controlled with debouncing)
    pub show_spinner: bool,
    /// Start time for spinner animation (set once at app creation, never reset)
    pub spinner_start: std::time::Instant,

    /// Query history navigation
    pub query_history: Vec<String>,
    /// Current position in query history
    pub history_index: Option<usize>,
    /// Saved input when navigating history
    pub saved_input: String,

    /// Command history navigation (for interactive mode)
    pub cmd_history: Vec<String>,
    /// Current position in command history
    pub cmd_history_index: Option<usize>,
    /// Saved command input when navigating history
    pub saved_cmd_input: String,

    /// Skim configuration options
    pub options: SkimOptions,
    /// The command being executed
    pub cmd: String,
    /// Pre-computed layout template built from options; rebuilt when options change.
    pub layout_template: LayoutTemplate,
    /// The header height used when `layout_template` was last built.
    /// Used to detect when multiline header items arrive and the template needs
    /// to be rebuilt to allocate the correct number of rows.
    last_header_height: u16,
    /// Concrete widget areas for the last rendered frame; updated in `render()`.
    pub layout: AppLayout,
    /// Last time preview was spawned (for debouncing)
    pub last_preview_spawn: std::time::Instant,
    /// Whether a preview run was debounced and needs to be retried
    pub pending_preview_run: bool,
    /// Number of matched items when the last preview ran, if its command uses them (`{*}`)
    matched_preview: Option<usize>,
    #[cfg(unix)]
    popup_zoomed: bool,
    reader_timer: std::time::Instant,
    items_just_updated: bool,
    /// Records if we are scrolling (mouse down on the scrollbar and no mouse up yet)
    currently_scrolling: bool,
    /// Time of the previous left click, used to recognize `double-click` bindings.
    last_left_click: std::time::Instant,
    /// Set by [`Skim::check_reader`] once the reader has finished producing
    /// items. Reset on `reload`. Drives the one-shot `load` event.
    pub(crate) reader_done: bool,
    /// Whether the `load` event has been fired for the current read. Reset on
    /// `reload` so a new read fires `load` again.
    pub(crate) load_event_fired: bool,
    /// Set whenever a matcher run is (re)started; edge-triggers the one-shot
    /// `result` (and `zero`/`one`) events once that run completes, polled from
    /// the heartbeat.
    pub(crate) result_pending: bool,
    result_revision: usize,
    zero_or_one_pending: Option<usize>,
    /// Whether freed memory was given back to the OS since the last search
    /// (done once, when skim becomes idle).
    memory_released: bool,
    /// The last item that had focus, tracked so the `focus` event fires only
    /// when the focused item actually changes on cursor movement.
    last_focused: Option<MatchedItem>,
}

impl Widget for &mut App {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut res = SkimRender::default();
        self.term_area = area;
        let has_border = self.options.border.is_some();

        // Update header with reserved items (from --header-lines).  When
        // --multiline is active a header-line item may occupy more rows than
        // the initial estimate (which was based purely on item count).  Detect
        // that change and rebuild the layout template so the header area gets
        // the right height before the frame is drawn.
        self.header.set_header_lines(self.item_pool.reserved());
        let current_header_height = self.header.height();
        if current_header_height != self.last_header_height {
            self.last_header_height = current_header_height;
            self.layout_template = LayoutTemplate::from_options(&self.options, current_header_height);
        }
        self.layout = self.layout_template.apply(area);

        if let Some(header_area) = self.layout.header_area {
            res |= self.header.render(header_area, buf);
        }

        if let Some(preview_area) = self.layout.preview_area {
            res |= self.preview.render(preview_area, buf);
        }

        if self.item_list.keep_on_reload
            && self.reader_done
            && self.matcher_control.stopped()
            && self.item_pool.num_not_taken() == 0
            && self.matcher_control.total_matches() == 0
            && !self.options.no_clear_if_empty
        {
            self.item_list.clear();
        }
        res |= self.item_list.render(self.layout.list_area, buf);

        // Render the input after the item list so that the status shows correct information.
        self.input.status_info = if self.options.info.display == InfoDisplay::Hidden {
            None
        } else {
            Some(StatusInfo {
                total: self.item_pool.len(),
                matched: self.item_list.count(),
                processed: self.matcher_control.get_num_processed(),
                show_spinner: self.show_spinner,
                matcher_mode: if self.options.regex {
                    "RE".to_string()
                } else {
                    String::new()
                },
                multi_selection: self.options.multi,
                selected: self.item_list.selection.len(),
                current_item_idx: self.item_list.current,
                hscroll_offset: i64::from(self.item_list.manual_hscroll),
                start: Some(self.spinner_start),
                inline_separator: self
                    .options
                    .info
                    .separator()
                    .unwrap_or(super::statusline::DEFAULT_SEPARATOR)
                    .to_string(),
                spinner: self.options.spinner.clone(),
            })
        };
        res |= self.input.render(self.layout.input_area, buf);

        // Cursor position needs to account for input border and title.
        self.cursor_pos = (
            self.layout.input_area.x + self.input.cursor_pos() + u16::from(has_border),
            self.layout.input_area.y
                + if has_border {
                    1
                } else if self.options.layout == TuiLayout::Reverse {
                    0
                } else {
                    self.layout.input_area.height.saturating_sub(1)
                },
        );
        if res.run_preview || self.matched_preview_is_stale(res.items_updated) {
            self.pending_preview_run = true;
        }
    }
}

impl Default for App {
    fn default() -> Self {
        let theme = Arc::new(crate::theme::ColorTheme::default());
        let opts = SkimOptions::default();
        let header = Header::from_options(&opts, theme.clone());
        let initial_header_height = header.height();
        let layout_template = LayoutTemplate::from_options(&opts, initial_header_height);
        let layout = layout_template.apply(Rect::default());
        let (reader_threads, matcher_threads) = thread_pool::partition_threads(*NUM_THREADS);
        Self {
            input: Input::from_options(&opts, theme.clone()),
            preview: Preview::from_options(&opts, theme.clone()),
            header,
            item_list: ItemList::from_options(&opts, theme.clone()),
            matcher_pool: Arc::new(ThreadPool::new(matcher_threads)),
            reader_pool: Arc::new(ThreadPool::new(reader_threads)),
            item_pool: Arc::default(),
            theme,
            should_quit: false,
            final_action: None,
            last_action: None,
            last_key: None,
            cursor_pos: (0, 0),
            term_area: Rect::default(),
            matcher: Matcher::builder(Rc::new(ExactOrFuzzyEngineFactory::builder().build()))
                .case(crate::CaseMatching::default())
                .build(),
            yank_register: String::new(),
            matcher_control: MatcherControl::default(),
            matcher_timer: std::time::Instant::now(),
            last_matcher_restart: std::time::Instant::now(),
            pending_matcher_restart: false,
            matched_query: Some(String::new()),
            needs_render: Arc::new(AtomicBool::new(true)),
            last_render_timer: std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap(),
            // spinner initial state
            spinner_last_change: std::time::Instant::now(),
            show_spinner: false,
            spinner_start: std::time::Instant::now(),
            query_history: Vec::new(),
            history_index: None,
            saved_input: String::new(),
            cmd_history: Vec::new(),
            cmd_history_index: None,
            saved_cmd_input: String::new(),
            options: opts,
            cmd: String::new(),
            #[cfg(unix)]
            popup_zoomed: false,
            last_header_height: initial_header_height,
            layout_template,
            layout,
            last_preview_spawn: std::time::Instant::now(),
            pending_preview_run: false,
            matched_preview: None,
            reader_timer: std::time::Instant::now(),
            items_just_updated: false,
            currently_scrolling: false,
            last_left_click: std::time::Instant::now()
                .checked_sub(DOUBLE_CLICK_INTERVAL * 2)
                .unwrap(),
            reader_done: false,
            load_event_fired: false,
            result_pending: false,
            result_revision: 0,
            zero_or_one_pending: None,
            memory_released: false,
            last_focused: None,
        }
    }
}

impl App {
    /// Creates a new App from skim options.
    ///
    /// # Panics
    ///
    /// Panics if the thread pool cannot be built (system resource exhaustion).
    #[must_use]
    pub fn from_options(options: SkimOptions, theme: Arc<crate::theme::ColorTheme>, cmd: String) -> Self {
        let header = Header::from_options(&options, theme.clone());
        let initial_header_height = header.height();
        let layout_template = LayoutTemplate::from_options(&options, initial_header_height);
        let layout = layout_template.apply(Rect::default());
        let (mut reader_threads, mut matcher_threads) = thread_pool::partition_threads(*NUM_THREADS);
        if options.flags.contains(&crate::options::FeatureFlag::SingleReader) {
            reader_threads = 1;
        }
        if let Some(threads) = options.threads {
            let available = NUM_THREADS.saturating_sub(reader_threads).max(1);
            matcher_threads = if threads == 0 {
                available
            } else {
                usize::from(threads).min(available)
            };
        }
        if options.flags.contains(&crate::options::FeatureFlag::SingleMatcher) {
            matcher_threads = 1;
        }
        Self {
            input: Input::from_options(&options, theme.clone()),
            preview: Preview::from_options(&options, theme.clone()),
            header,
            matcher_pool: Arc::new(ThreadPool::new(matcher_threads)),
            reader_pool: Arc::new(ThreadPool::new(reader_threads)),
            item_pool: Arc::new(ItemPool::from_options(&options)),
            item_list: ItemList::from_options(&options, theme.clone()),
            theme,
            should_quit: false,
            final_action: None,
            last_action: None,
            last_key: None,
            cursor_pos: (0, 0),
            term_area: Rect::default(),
            matcher: Matcher::from_options(&options),
            yank_register: String::new(),
            matcher_control: MatcherControl::default(),
            reader_timer: std::time::Instant::now(),
            matcher_timer: std::time::Instant::now(),
            last_matcher_restart: std::time::Instant::now(),
            pending_matcher_restart: false,
            matched_query: Some(String::new()),
            needs_render: Arc::new(AtomicBool::new(true)),
            last_render_timer: std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap(),
            // spinner initial state
            spinner_last_change: std::time::Instant::now(),
            show_spinner: false,
            spinner_start: std::time::Instant::now(),
            items_just_updated: false,
            query_history: options.query_history.clone(),
            history_index: None,
            saved_input: String::new(),
            cmd_history: options.cmd_history.clone(),
            cmd_history_index: None,
            saved_cmd_input: String::new(),
            options,
            cmd,
            #[cfg(unix)]
            popup_zoomed: false,
            last_header_height: initial_header_height,
            layout_template,
            layout,
            last_preview_spawn: std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap(),
            pending_preview_run: false,
            matched_preview: None,
            currently_scrolling: false,
            last_left_click: std::time::Instant::now()
                .checked_sub(DOUBLE_CLICK_INTERVAL * 2)
                .unwrap(),
            reader_done: false,
            load_event_fired: false,
            result_pending: false,
            result_revision: 0,
            zero_or_one_pending: None,
            memory_released: false,
            last_focused: None,
        }
    }

    /// Rebuild the layout template for the given terminal dimensions.
    ///
    /// The template encodes all option-derived constraints; `apply` in render
    /// is then a cheap set of rect splits with no option inspection.
    /// Called on `Event::Resize(cols, rows)` and whenever a layout-affecting
    /// option changes (e.g. `TogglePreview`).
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.layout_template = LayoutTemplate::from_options(&self.options, self.header.height());
        self.layout = self.layout_template.apply(Rect::new(0, 0, cols, rows));
    }

    /// Calculate preview offset from offset expression (e.g., "+123", "+{2}", "+{2}-2")
    fn calculate_preview_offset(&self, offset_expr: &str) -> u16 {
        // Remove the leading '+'
        let expr = offset_expr.trim_start_matches('+');

        // Substitute field placeholders using printf
        let substituted = self.expand_cmd(expr, true);
        // Evaluate the expression (handle simple arithmetic like "321-2")
        if let Some((left, right)) = substituted.split_once('-') {
            let left_val = left.trim_matches(|x: char| !x.is_numeric()).parse::<u16>().unwrap_or(0);
            let right_val = right
                .trim_matches(|x: char| !x.is_numeric())
                .parse::<u16>()
                .unwrap_or(0);
            left_val.saturating_sub(right_val)
        } else if let Some((left, right)) = substituted.split_once('+') {
            let left_val = left.trim_matches(|x: char| !x.is_numeric()).parse::<u16>().unwrap_or(0);
            let right_val = right
                .trim_matches(|x: char| !x.is_numeric())
                .parse::<u16>()
                .unwrap_or(0);
            left_val.saturating_add(right_val)
        } else {
            substituted
                .trim_matches(|x: char| !x.is_numeric())
                .parse::<u16>()
                .unwrap_or(0)
        }
    }

    fn needs_render(&mut self) {
        self.needs_render.store(true, Ordering::Relaxed);
    }

    /// Call after items are added or filtered (e.g., `Event::NewItem`, matcher completes)
    fn on_items_updated(&mut self) {
        self.pending_matcher_restart = true;
        trace!("Got new items, len {}", self.item_pool.len());
        // mark reader activity and reset reader timer
        self.reader_timer = std::time::Instant::now();
        self.items_just_updated = true;
    }

    /// Call after selection changes (e.g., selection actions, `Event::Key`).
    ///
    /// Emits the `focus` event when the focused item actually changed, so a
    /// `focus:<action>` binding runs on cursor movement.
    fn on_selection_changed(&mut self) -> Vec<QueuedEvent> {
        let mut events = vec![Event::RunPreview.into()];
        events.extend(self.take_focus_event().map(QueuedEvent::from));
        events
    }

    /// Returns a `focus` event if the focused item changed since the last call,
    /// updating the tracked item. Used by [`Self::on_selection_changed`].
    fn take_focus_event(&mut self) -> Option<Event> {
        let focused = self.item_list.selected();
        let same = match (&self.last_focused, &focused) {
            (Some(a), Some(b)) => {
                Arc::ptr_eq(&a.item, &b.item)
                    || a.downcast_item::<DefaultSkimItem>()
                        .zip(b.downcast_item::<DefaultSkimItem>())
                        .is_some_and(|(a, b)| a.same_pooled_row(b))
            }
            (a, b) => a.is_none() && b.is_none(),
        };
        if same {
            return None;
        }
        self.last_focused = focused;
        Some(Event::Key(SkimEvent::Focus.into()))
    }

    /// Polls the async reader/matcher state and returns any newly-due
    /// completion events (`load`, `result`, `zero`, `one`).
    ///
    /// Each is edge-triggered by a flag so it fires once per read / search:
    /// Poll for `load` and `result`, and remember a result that can trigger `zero` or `one`.
    fn poll_completion_events(&mut self) -> Vec<QueuedEvent> {
        let mut events = Vec::new();

        if self.reader_done
            && !self.load_event_fired
            && self.matcher_control.stopped()
            && self.item_pool.num_not_taken() == 0
        {
            self.load_event_fired = true;
            events.push(Event::Key(SkimEvent::Load.into()).into());
        }

        // Idle: all items read and matched, and the results are displayed.
        if !self.memory_released
            && !self.result_pending
            && self.reader_done
            && self.matcher_control.stopped()
            && self.item_pool.num_not_taken() == 0
            && self.item_list.processed_items.lock().is_ok_and(|p| p.is_none())
        {
            self.memory_released = true;
            self.release_memory();
        }

        if self.result_pending && self.matcher_control.stopped() {
            self.result_pending = false;
            events.push(Event::Key(SkimEvent::Result.into()).into());
            self.zero_or_one_pending = (self.matcher_control.total_matches() <= 1).then_some(self.result_revision);
        }

        events
    }

    fn current_zero_or_one_event(&self) -> Option<SkimEvent> {
        if self.pending_matcher_restart
            || !self.reader_done
            || !self.matcher_control.stopped()
            || self.result_pending
            || self.item_pool.num_not_taken() != 0
            || self.matcher_control.cancelled()
        {
            return None;
        }
        match self.matcher_control.total_matches() {
            0 => Some(SkimEvent::Zero),
            1 => Some(SkimEvent::One),
            _ => None,
        }
    }

    pub(crate) fn ready_event(&self, event: QueuedEvent) -> Option<QueuedEvent> {
        match event.guard {
            Some(EventGuard::CurrentResult(revision)) if revision != self.result_revision => None,
            _ => Some(event),
        }
    }

    pub(crate) fn dispatch_idle_completion<B: Backend>(&mut self, tui: &mut Tui<B>) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        // Keys and result bindings can enqueue actions. Let those actions run first.
        if !self.should_quit
            && self.load_event_fired
            && tui.event_rx.is_empty()
            && let Some(revision) = self.zero_or_one_pending
            && let Some(event) = self.current_zero_or_one_event()
        {
            self.zero_or_one_pending = None;
            let event = QueuedEvent::from(Event::Key(event.into())).guarded_by(EventGuard::CurrentResult(revision));
            if let Some(event) = self.ready_event(event) {
                self.handle_ready_event(tui, &event)?;
            }
        }
        Ok(())
    }

    /// Dispatch an event from the TUI queue without a [`crate::Skim`] session.
    ///
    /// # Errors
    ///
    /// Returns an error if dispatch fails or if the event needs the session's reader.
    pub fn handle_queued_event<B: Backend>(&mut self, tui: &mut Tui<B>, event: QueuedEvent) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        if let Some(event) = self.ready_event(event) {
            if matches!(event.data, Event::Reload(_)) {
                bail!("Reload requires Skim::handle_queued_event");
            }
            self.handle_ready_event(tui, &event)?;
        }
        self.dispatch_idle_completion(tui)
    }

    pub(crate) fn handle_ready_event<B: Backend>(&mut self, tui: &mut Tui<B>, event: &QueuedEvent) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        if let (Some(EventGuard::CurrentResult(_)), Event::Key(key)) = (event.guard, &event.data) {
            // Do not queue actions that would outlive the result check.
            for action in self.handle_key(key) {
                self.dispatch_event(tui, &action, event.trigger_key)?;
                if self.should_quit {
                    break;
                }
            }
            Ok(())
        } else {
            self.dispatch_event(tui, &event.data, event.trigger_key)
        }
    }

    /// Gives back the spare capacity of the item pool and any memory that the
    /// allocator still holds once skim is idle.
    fn release_memory(&mut self) {
        self.item_pool.shrink_to_fit();
        // The matcher threads are idle now, so the allocator would keep it.
        crate::release_freed_memory();
    }

    /// Call when query changes (e.g., `AddChar`, `BackwardDeleteChar`, etc.)
    fn on_query_changed(&mut self, trigger_key: Option<KeyEvent>) -> Vec<QueuedEvent> {
        // In interactive mode with --cmd, execute the command with {} substitution
        if self.options.interactive && self.options.cmd.is_some() {
            return match self.expand_shell_cmd(&self.cmd, true) {
                Ok(cmd) => vec![self.reload_event(cmd, trigger_key)],
                Err(err) => {
                    log::warn!("Command expansion rejected: {err}");
                    vec![]
                }
            };
        }
        self.restart_matcher_debounced();
        vec![Event::Key(SkimEvent::Change.into()).into(), Event::RunPreview.into()]
    }

    fn update_spinner(&mut self) {
        let matcher_running = !self.matcher_control.stopped();
        let time_since_match = self.matcher_timer.elapsed();
        let reading = self.item_pool.num_not_taken() != 0;

        let should_show_spinner = reading || (matcher_running && time_since_match.as_millis() > MATCHER_DEBOUNCE_MS);

        if should_show_spinner && !self.show_spinner {
            self.toggle_spinner();
        } else if !should_show_spinner && self.show_spinner {
            // Hide spinner only after grace period to avoid flickering
            if self.spinner_last_change.elapsed().as_millis() >= HIDE_GRACE_MS {
                self.toggle_spinner();
            }
        }
        if self.show_spinner {
            self.needs_render.store(true, Ordering::Relaxed);
        }
    }

    fn uses_matched(&self, cmd: &str) -> bool {
        crate::template::uses_matched(cmd, &self.options.replstr)
    }

    /// Whether the preview shows an old list of matched items.
    fn matched_preview_is_stale(&self, items_updated: bool) -> bool {
        match self.matched_preview {
            // The list can also be cleared without new results
            Some(len) => items_updated || len != self.item_list.len(),
            // Without a current item, only the global command can run
            None => {
                items_updated
                    && self.item_list.selected().is_none()
                    && self.options.preview.as_ref().is_some_and(|cmd| self.uses_matched(cmd))
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn run_preview<B: Backend>(&mut self, tui: &mut Tui<B>) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        // Debounce preview spawning to prevent overwhelming the system during rapid scrolling
        const DEBOUNCE_MS: u64 = 50;
        let now = std::time::Instant::now();
        let elapsed = now.duration_since(self.last_preview_spawn);

        if elapsed.as_millis() < u128::from(DEBOUNCE_MS) {
            // Mark that we have a pending preview to run after the debounce period
            self.pending_preview_run = true;
            return Ok(());
        }

        self.pending_preview_run = false;
        self.last_preview_spawn = now;
        self.matched_preview = None;

        #[cfg(feature = "image")]
        let quote_cmd = self.options.image.is_none();
        #[cfg(not(feature = "image"))]
        let quote_cmd = true;

        if let Some(preview_opt) = &self.options.preview
            && let Some(item) = self.item_list.selected()
        {
            let selection: Vec<_> = self.item_list.selection.iter().map(|i| i.text().into_owned()).collect();
            let selection_str: Vec<_> = selection.iter().map(std::string::String::as_str).collect();
            let selected = self.item_list.selected();
            let ctx = PreviewContext {
                query: &self.input.value,
                cmd_query: if self.options.interactive {
                    &self.input.value
                } else {
                    self.options.cmd_query.as_deref().unwrap_or(&self.input.value)
                },
                width: self.preview.cols as usize,
                height: self.preview.rows as usize,
                current_index: selected.as_ref().map(|i| i.index).unwrap_or_default(),
                current_selection: &selected.map(|i| i.text().into_owned()).unwrap_or_default(),
                selected_indices: &self.item_list.selection.iter().map(|v| v.index).collect::<Vec<_>>(),
                selections: &selection_str,
            };
            let preview = item.preview(ctx);
            let preview_ready = !matches!(
                preview,
                ItemPreview::Global | ItemPreview::Command(_) | ItemPreview::CommandWithPos(_, _)
            );
            let cmd = match &preview {
                ItemPreview::Command(cmd) | ItemPreview::CommandWithPos(cmd, _) => Some(cmd),
                ItemPreview::Global => Some(preview_opt),
                _ => None,
            };
            if cmd.is_some_and(|cmd| self.uses_matched(cmd)) {
                self.matched_preview = Some(self.item_list.len());
            }
            match preview {
                ItemPreview::Command(cmd) => {
                    let (env, unset) = self.child_env_snapshot(None);
                    self.preview
                        .spawn(tui, &self.expand_shell_cmd(&cmd, quote_cmd)?, &env, &unset)?;
                }
                ItemPreview::Text(t) | ItemPreview::AnsiText(t) => {
                    self.preview.content(&t.bytes().collect::<Vec<_>>())?;
                }
                ItemPreview::CommandWithPos(cmd, preview_position) => {
                    // Execute command and apply position after content is ready
                    let (env, unset) = self.child_env_snapshot(None);
                    self.preview
                        .spawn(tui, &self.expand_shell_cmd(&cmd, quote_cmd)?, &env, &unset)?;

                    // Apply position offsets
                    let v_scroll = match preview_position.v_scroll {
                        crate::tui::Size::Fixed(n) => n,
                        crate::tui::Size::Neg(n) => self.preview.rows.saturating_sub(n),
                        crate::tui::Size::Percent(p) => {
                            u16::try_from(u32::from(self.preview.rows) * u32::from(p) / 100).unwrap_or(u16::MAX)
                        }
                    };
                    let v_offset = match preview_position.v_offset {
                        crate::tui::Size::Fixed(n) => n,
                        crate::tui::Size::Neg(n) => self.preview.rows.saturating_sub(n),
                        crate::tui::Size::Percent(p) => {
                            u16::try_from(u32::from(self.preview.rows) * u32::from(p) / 100).unwrap_or(u16::MAX)
                        }
                    };
                    self.preview.scroll_y = usize::from(v_scroll);
                    self.preview.scroll_down(v_offset);

                    let h_scroll = match preview_position.h_scroll {
                        crate::tui::Size::Fixed(n) => n,
                        crate::tui::Size::Neg(n) => self.preview.cols.saturating_sub(n),
                        crate::tui::Size::Percent(p) => {
                            u16::try_from(u32::from(self.preview.cols) * u32::from(p) / 100).unwrap_or(u16::MAX)
                        }
                    };
                    let h_offset = match preview_position.h_offset {
                        crate::tui::Size::Fixed(n) => n,
                        crate::tui::Size::Neg(n) => self.preview.cols.saturating_sub(n),
                        crate::tui::Size::Percent(p) => {
                            u16::try_from(u32::from(self.preview.cols) * u32::from(p) / 100).unwrap_or(u16::MAX)
                        }
                    };
                    self.preview.scroll_x = usize::from(h_scroll).saturating_add(usize::from(h_offset));
                }
                ItemPreview::TextWithPos(t, preview_position) | ItemPreview::AnsiWithPos(t, preview_position) => self
                    .preview
                    .content_with_position(&t.bytes().collect::<Vec<_>>(), preview_position)?,
                ItemPreview::Global => {
                    let (env, unset) = self.child_env_snapshot(None);
                    self.preview
                        .spawn(tui, &self.expand_shell_cmd(preview_opt, quote_cmd)?, &env, &unset)?;
                }
            }
            if preview_ready {
                let _ = tui.queue_event(Event::PreviewReady);
            }
        } else if let Some(cmd) = &self.options.preview
            && self.uses_matched(cmd)
        {
            // Like fzf, `{*}` does not need a current item
            self.matched_preview = Some(self.item_list.len());
            let (env, unset) = self.child_env_snapshot(None);
            self.preview
                .spawn(tui, &self.expand_shell_cmd(cmd, quote_cmd)?, &env, &unset)?;
        } else if let Some(cb) = &self.options.preview_fn {
            let selection: Vec<Arc<dyn SkimItem>>;
            if self.options.multi {
                selection = self.item_list.selection.iter().map(|i| i.item.clone()).collect();
            } else if let Some(sel) = self.item_list.selected() {
                selection = vec![sel.item];
            } else {
                selection = Vec::new();
            }
            let current = self.item_list.selected().map(|item| item.item);
            self.preview
                .spawn_callback(tui, cb, self.options.preview_window.pty, selection, current);
        }
        Ok(())
    }

    /// Handles a TUI event and updates application state
    ///
    /// # Errors
    ///
    /// Returns an error if drawing, sending events, or spawning a preview fails.
    pub fn handle_event<B: Backend>(&mut self, tui: &mut Tui<B>, event: &Event) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        self.dispatch_event(tui, event, None)
    }

    #[allow(clippy::too_many_lines)]
    fn dispatch_event<B: Backend>(
        &mut self,
        tui: &mut Tui<B>,
        event: &Event,
        trigger_key: Option<KeyEvent>,
    ) -> Result<()>
    where
        B::Error: Send + Sync + 'static,
    {
        trace!("handling event {event:?}");
        match event {
            Event::Render => {
                // Always render to avoid freezing, but the render function itself can optimize
                tui.get_frame();
                let started = std::time::Instant::now();
                tui.draw(|f| {
                    f.render_widget(&mut *self, f.area());
                    f.set_cursor_position(self.cursor_pos);
                })?;
                trace!("render done in {:?}", started.elapsed());
                // Matcher output is applied to the item list during rendering,
                // so this is where result-driven focus changes become observable.
                if let Some(event) = self.take_focus_event() {
                    tui.queue_event(event)?;
                }
            }
            Event::Heartbeat | Event::Tick => {
                // Heartbeat is used for periodic UI updates
                self.update_spinner();
                if self.preview.is_loading() {
                    self.needs_render.store(true, Ordering::Relaxed);
                }

                if self.pending_matcher_restart {
                    self.restart_matcher(true);
                }
                if self.needs_render.load(Ordering::Relaxed)
                    && self.last_render_timer.elapsed().as_millis() > 1000 / u128::from(TICK_RATE)
                {
                    debug!("Triggering render");
                    self.needs_render.store(false, Ordering::Relaxed);
                    self.last_render_timer = std::time::Instant::now();
                    tui.queue_event(Event::Render)?;
                }

                // Fire the reader/matcher-completion events (`load`, `result`,
                // `zero`, `one`). These track async state that has no synchronous
                // callback, so they are polled here on the heartbeat rather than
                // in the render path. A `Render` is queued first so a binding
                // that inspects the list (e.g. `load:first`) sees the final one.
                let completion_events = self.poll_completion_events();
                if !completion_events.is_empty() {
                    tui.queue_event(Event::Render)?;
                    for evt in completion_events {
                        tui.queue_event(evt)?;
                    }
                    // The matcher interval can be off when an app appends items to a running batch.
                    if self.item_pool.num_not_taken() > 0 {
                        self.restart_matcher(false);
                    }
                }

                // Check if a debounced preview run needs to be executed
                if self.pending_preview_run
                    && let Err(e) = self.run_preview(tui)
                {
                    warn!("Heartbeat RunPreview: error {e:?}");
                }
            }
            Event::RunPreview => {
                if let Err(e) = self.run_preview(tui) {
                    warn!("RunPreview: error {e:?}");
                }
            }
            Event::RunExecute(cmd, env, unset) => {
                tui.run_execute(cmd, env, unset)?;
                self.handle_event(tui, &Event::Redraw)?;
            }
            Event::Clear => {
                tui.clear()?;
            }
            Event::Redraw => {
                // Avoid `Event::Redraw` (which calls `tui.clear()`): ratatui's
                // `Terminal::clear` first queries the cursor position, and
                // crossterm writes that query (`ESC [ 6 n`) to *stdout*. skim
                // renders to stderr and its stdout is frequently redirected
                // (`sk > file`, `find | sk | …`); there the query reaches no
                // terminal, no reply ever comes, and the UI stalls for seconds
                // before erroring out. Resetting both of ratatui's diff buffers
                // instead makes the next draw repaint every cell — no cursor
                // query, and it works for both fullscreen and inline viewports.
                tui.force_full_redraw();
                self.handle_event(tui, &Event::Render)?;
            }
            Event::ToggleZoom => {
                if tui.is_fullscreen {
                    #[cfg(unix)]
                    crate::popup::toggle_zoom(&mut self.popup_zoomed);
                } else {
                    tui.toggle_zoom()?;
                    self.handle_event(tui, &Event::Redraw)?;
                    self.handle_event(tui, &Event::RunPreview)?;
                }
            }
            Event::Quit | Event::Close => self.should_quit = true,
            Event::PreviewReady => {
                self.preview.mark_ready();
                // Apply preview offset if configured
                if let Some(offset_expr) = &self.options.preview_window.offset {
                    let offset = self.calculate_preview_offset(offset_expr);
                    self.preview.set_offset(offset);
                }
                self.needs_render();
            }
            Event::Error(msg) => {
                tui.exit()?;
                bail!(msg.to_owned());
            }
            Event::Action(act) => {
                for evt in self.handle_action(act, trigger_key)? {
                    tui.queue_event(evt.with_trigger_key(trigger_key))?;
                }
                if self.should_quit && self.final_action.is_none() {
                    self.final_action = Some(act.clone());
                }
                tui.queue_event(Event::Render)?;
            }
            Event::Key(key) => {
                let trigger_key = if SkimEvent::from_key_code(key.code).is_none() {
                    Some(*key)
                } else {
                    trigger_key
                };
                for evt in self.handle_key(key) {
                    tui.queue_event(QueuedEvent::from(evt).with_trigger_key(trigger_key))?;
                }
            }
            Event::Paste(text) => {
                // Strip newlines/carriage returns from pasted text so they don't
                // trigger Accept or get inserted as invisible characters.
                let cleaned: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
                if !cleaned.is_empty() {
                    self.input.insert_str(&cleaned);
                    let events = self.on_query_changed(trigger_key);
                    for evt in events {
                        tui.queue_event(evt)?;
                    }
                }
            }
            Event::Resize(cols, rows) => {
                tui.resize_inline(*cols, *rows)?;
                self.handle_event(tui, &Event::Render)?;
                self.handle_event(tui, &Event::RunPreview)?;
            }
            Event::Mouse(mouse_event) => {
                let events = self.handle_mouse(*mouse_event)?;
                for evt in events {
                    tui.queue_event(evt)?;
                }
            }
            Event::InvalidInput => {
                warn!("Received invalid input");
            }
            Event::ClearItems => {
                // The old items stay displayed until the new results arrive.
                let old = self.item_pool.clear_pages();
                self.item_list.detach_from_pool(&self.item_pool, old);
                self.restart_matcher(true);
            }
            Event::AppendItems(items) => {
                self.item_pool.append(items.to_owned());
                self.restart_matcher(false);
            }
            Event::Reload(_) => {
                unreachable!("Reload is handled by the TUI event loop in lib.rs")
            }
        }

        if self.should_quit && tui.zoomed && tui.no_clear {
            tui.toggle_zoom()?;
            self.handle_event(tui, &Event::Redraw)?;
        }
        if matches!(event, Event::Quit | Event::Close) {
            tui.exit()?;
        }
        Ok(())
    }
    /// Handles new items received from the reader
    pub fn handle_items(&mut self, items: Vec<Arc<dyn SkimItem>>) {
        self.item_pool.append(items);
        trace!("Got new items, len {}", self.item_pool.len());
        self.on_items_updated();
    }
    fn handle_key(&mut self, key: &KeyEvent) -> Vec<Event> {
        let normalized_key = KeyEvent::new(key.code, key.modifiers);
        debug!("key event: {key:?}, normalized: {normalized_key:?}");

        match SkimEvent::from_key_code(key.code) {
            // Validate that the zero or one event is still valid
            Some(event @ (SkimEvent::Zero | SkimEvent::One)) if Some(event) != self.current_zero_or_one_event() => {
                return Vec::new();
            }
            // Record real key presses, not synthetic events, for child processes.
            None => self.last_key = Some(crate::binds::key_name(key)),
            _ => {}
        }

        if let Some(act) = &self.options.keymap.get(&normalized_key) {
            debug!("{act:?}");
            return act.iter().map(|a| Event::Action(a.clone())).collect();
        }
        match key.modifiers {
            KeyModifiers::CONTROL => {
                if let Char('c') = key.code {
                    return vec![Event::Quit];
                }
            }
            KeyModifiers::NONE => {
                if let Char(c) = key.code {
                    return vec![Event::Action(Action::AddChar(c))];
                }
            }
            KeyModifiers::SHIFT => {
                if let Char(c) = key.code {
                    return vec![Event::Action(Action::AddChar(c.to_uppercase().next().unwrap()))];
                }
            }
            _ => (),
        }
        vec![]
    }

    /// Runs an action, then directly dispatches any follow-up actions bound to it.
    ///
    /// Follow-ups use non-recursive (`noremap`) semantics: an action in the
    /// follow-up chain does not trigger its own follow-up binding. If the chain
    /// contains [`Action::Suppress`], the triggering action is skipped.
    fn handle_action(&mut self, act: &Action, trigger_key: Option<KeyEvent>) -> Result<Vec<QueuedEvent>> {
        let follow = self.options.action_binds.get(act.name()).cloned();
        let suppress_default = follow
            .as_ref()
            .is_some_and(|chain| chain.iter().any(|a| matches!(a, Action::Suppress)));

        let mut events = if suppress_default {
            Vec::new()
        } else {
            self.dispatch_action(act, trigger_key)?
        };
        if let Some(chain) = follow {
            for action in chain.iter().filter(|a| !matches!(a, Action::Suppress)) {
                events.extend(self.dispatch_action(action, trigger_key)?);
            }
        }
        Ok(events)
    }

    fn dispatch_conditional(
        &mut self,
        condition: bool,
        then: &str,
        otherwise: Option<&str>,
        trigger_key: Option<KeyEvent>,
    ) -> Result<Vec<QueuedEvent>> {
        let Some(chain) = condition.then_some(then).or(otherwise) else {
            return Ok(Vec::new());
        };
        // `if-*` branch chains are stored unparsed (see `parse_action`), so an
        // invalid action name only surfaces here, at dispatch time. Log and
        // skip the chain instead of erroring out of the event loop, matching
        // the invalid-chain handling of `parse_action_binds`.
        let actions = match crate::binds::parse_action_chain(chain) {
            Ok(actions) => actions,
            Err(err) => {
                warn!("Ignoring conditional action chain `{chain}`: {err}");
                return Ok(Vec::new());
            }
        };
        let mut events = Vec::new();
        for action in actions {
            events.extend(self.dispatch_action(&action, trigger_key)?);
        }
        Ok(events)
    }

    #[allow(clippy::too_many_lines)]
    fn dispatch_action(&mut self, act: &Action, trigger_key: Option<KeyEvent>) -> Result<Vec<QueuedEvent>> {
        #[allow(clippy::enum_glob_use)]
        use Action::*;
        use ratatui::widgets::ListDirection::{BottomToTop, TopToBottom};
        // `SKIM_ACTION`/`FZF_ACTION` report the action that is running, so a
        // child spawned by this action sees its own name even when the action
        // was reached through a follow-up (`act-up:execute-silent(…)`) or a
        // conditional chain.
        self.last_action = Some(act.name().to_string());
        match act {
            Abort | Accept(_) => {
                self.should_quit = true;
                self.final_action = Some(act.clone());
            }
            AddChar(c) => {
                self.input.insert(*c);
                return Ok(self.on_query_changed(trigger_key));
            }
            AppendAndSelect => {
                let value = self.input.value.clone();
                let item: Arc<dyn SkimItem> = Arc::new(value);
                let len = self.item_pool.append(vec![item.clone()]);
                let index = len.saturating_sub(1);
                // A line reserved for the header has no index in the matchable pool:
                // it is shown in the header, not listed or selected.
                if len != 0 {
                    let rank = Rank {
                        index: i32::try_from(index)?,
                        ..Rank::default()
                    };
                    let entry = MatchEntry::new(&rank, &self.matcher.rank_builder);
                    self.item_list.append(&self.item_pool, &mut vec![entry]);
                    self.item_list.selection.insert(MatchedItem::new(item, index, 0));
                }
                self.restart_matcher_debounced();
                return Ok(self.on_selection_changed());
            }
            BackwardChar => {
                self.input.move_cursor(-1);
            }
            BackwardDeleteChar => {
                if self.input.delete(-1).is_some() {
                    return Ok(self.on_query_changed(trigger_key));
                }
            }
            BackwardDeleteCharEof => {
                if self.input.is_empty() {
                    self.should_quit = true;
                    return Ok(vec![]);
                }
                self.input.delete(-1);
                return Ok(self.on_query_changed(trigger_key));
            }
            BackwardKillWord => {
                let deleted = self.input.delete_backward_word();
                if !deleted.is_empty() {
                    self.yank(deleted);
                    return Ok(self.on_query_changed(trigger_key));
                }
            }
            BackwardWord => {
                self.input.move_cursor_backward_word();
            }
            BeginningOfLine => {
                self.input.move_cursor_to(0);
            }
            Bind(spec) => {
                // Bind one or more `trigger:action[+action]` pairs, reusing the
                // same parsing/merging logic as the `--bind` CLI option.
                // Existing bindings for the same triggers are replaced.
                self.options.keymap.add_keymaps_str(spec);
                self.options.action_binds.extend(crate::binds::parse_action_binds(
                    crate::binds::split_top_level(spec, ',').into_iter(),
                ));
            }
            Cancel => {
                self.matcher_control.kill();
                self.result_pending = false;
                self.preview.kill();
            }
            ClearScreen => {
                return Ok(vec![Event::Clear.into()]);
            }
            DeleteChar => {
                if self.input.delete(0).is_some() {
                    return Ok(self.on_query_changed(trigger_key));
                }
            }
            DeleteCharEof => {
                if self.input.is_empty() {
                    self.should_quit = true;
                    return Ok(vec![]);
                } else if self.input.delete(0).is_some() {
                    return Ok(self.on_query_changed(trigger_key));
                }
            }
            DeselectAll => {
                if !self.item_list.selection.is_empty() {
                    self.item_list.selection = Default::default();
                    return Ok(self.on_selection_changed());
                }
            }
            Down(n) => {
                match self.item_list.direction {
                    TopToBottom => self.item_list.scroll_by(i32::from(*n)),
                    BottomToTop => self.item_list.scroll_by(-i32::from(*n)),
                }
                return Ok(self.on_selection_changed());
            }
            EndOfLine => {
                self.input.move_to_end();
            }
            Execute(cmd) => {
                // Running a foreground process needs the `Tui` (to suspend
                // skim's input reader and toggle terminal modes), which this
                // method does not have. Expand the command here and hand it to
                // the event loop, which runs it via `Event::RunExecute`.
                let expanded_cmd = self.expand_shell_cmd(cmd, true)?;
                debug!("execute: {expanded_cmd}");
                let (env, unset) = self.child_env_snapshot(trigger_key);
                return Ok(vec![Event::RunExecute(expanded_cmd, env, unset).into()]);
            }
            ExecuteSilent(cmd) => {
                let expanded_cmd = self.expand_shell_cmd(cmd, true)?;
                debug!("execute-silent: {expanded_cmd}");
                let mut command = crate::shell_cmd(&expanded_cmd);
                let (env, unset) = self.child_env_snapshot(trigger_key);
                super::util::apply_child_env(&mut command, &env, &unset);
                command.stdout(Stdio::null()).stderr(Stdio::null());
                let _ = command.spawn();
            }
            First | Top => {
                // Jump to first item (considering reserved items)
                self.item_list.jump_to_first();
                return Ok(self.on_selection_changed());
            }
            ForwardChar => {
                self.input.move_cursor(1);
            }
            ForwardWord => {
                self.input.move_cursor_forward_word();
            }
            IfQueryEmpty(then, otherwise) => {
                return self.dispatch_conditional(self.input.is_empty(), then, otherwise.as_deref(), trigger_key);
            }
            IfQueryNotEmpty(then, otherwise) => {
                return self.dispatch_conditional(!self.input.is_empty(), then, otherwise.as_deref(), trigger_key);
            }
            IfNonMatched(then, otherwise) => {
                return self.dispatch_conditional(self.item_list.is_empty(), then, otherwise.as_deref(), trigger_key);
            }
            // `ignore` is a no-op. `suppress` is also a no-op on its own; its
            // suppression effect is applied in `handle_action` when it appears in
            // an action's follow-up chain.
            Ignore | Suppress => (),
            KillLine => {
                let cursor = self.input.cursor_pos as usize;
                let deleted = self.input.split_off(cursor);
                self.yank(deleted);
                return Ok(self.on_query_changed(trigger_key));
            }
            KillWord => {
                let deleted = self.input.delete_forward_word();
                self.yank(deleted);
                return Ok(self.on_query_changed(trigger_key));
            }
            Last => {
                // Jump to last item
                self.item_list.jump_to_last();
                return Ok(self.on_selection_changed());
            }
            NextHistory => {
                // Use cmd_history in interactive mode, query_history otherwise
                let (history, history_index, saved_input) = if self.options.interactive {
                    (
                        &self.cmd_history,
                        &mut self.cmd_history_index,
                        &mut self.saved_cmd_input,
                    )
                } else {
                    (&self.query_history, &mut self.history_index, &mut self.saved_input)
                };

                if history.is_empty() {
                    return Ok(vec![]);
                }

                match *history_index {
                    None => {
                        // Already at most recent (current input), do nothing
                    }
                    Some(idx) => {
                        if idx + 1 >= history.len() {
                            // Move to most recent (restore saved input)
                            self.input.value = saved_input.clone();
                            self.input.move_to_end();
                            *history_index = None;
                        } else {
                            // Move forward in history (toward more recent)
                            let new_idx = idx + 1;
                            self.input.value = history[new_idx].clone();
                            self.input.move_to_end();
                            *history_index = Some(new_idx);
                        }
                    }
                }

                return Ok(self.on_query_changed(trigger_key));
            }
            HalfPageDown(n) => {
                let offset = i32::from(self.item_list.height) / 2;
                if self.options.layout == TuiLayout::Default {
                    self.item_list.scroll_by_rows(-offset * n);
                } else {
                    self.item_list.scroll_by_rows(offset * n);
                }
                return Ok(self.on_selection_changed());
            }
            HalfPageUp(n) => {
                let offset = i32::from(self.item_list.height) / 2;
                if self.options.layout == TuiLayout::Default {
                    self.item_list.scroll_by_rows(offset * n);
                } else {
                    self.item_list.scroll_by_rows(-offset * n);
                }
                return Ok(self.on_selection_changed());
            }
            PageDown(n) => {
                let offset = i32::from(self.item_list.height);
                if self.options.layout == TuiLayout::Default {
                    self.item_list.scroll_by_rows(-offset * n);
                } else {
                    self.item_list.scroll_by_rows(offset * n);
                }
                return Ok(self.on_selection_changed());
            }
            PageUp(n) => {
                let offset = i32::from(self.item_list.height);
                if self.options.layout == TuiLayout::Default {
                    self.item_list.scroll_by_rows(offset * n);
                } else {
                    self.item_list.scroll_by_rows(-offset * n);
                }
                return Ok(self.on_selection_changed());
            }
            PreviewUp(n) => {
                self.preview.scroll_up(u16::try_from(*n).unwrap_or(u16::MAX));
                self.needs_render();
            }
            PreviewDown(n) => {
                self.preview.scroll_down(u16::try_from(*n).unwrap_or(u16::MAX));
                self.needs_render();
            }
            PreviewLeft(n) => {
                self.preview.scroll_left(u16::try_from(*n).unwrap_or(u16::MAX));
                self.needs_render();
            }
            PreviewRight(n) => {
                self.preview.scroll_right(u16::try_from(*n).unwrap_or(u16::MAX));
                self.needs_render();
            }
            PreviewPageUp(_n) => {
                self.preview.page_up();
                self.needs_render();
            }
            PreviewPageDown(_n) => {
                self.preview.page_down();
                self.needs_render();
            }
            PreviousHistory => {
                // Use cmd_history in interactive mode, query_history otherwise
                let (history, history_index, saved_input) = if self.options.interactive {
                    (
                        &self.cmd_history,
                        &mut self.cmd_history_index,
                        &mut self.saved_cmd_input,
                    )
                } else {
                    (&self.query_history, &mut self.history_index, &mut self.saved_input)
                };

                if history.is_empty() {
                    return Ok(vec![]);
                }

                match *history_index {
                    None => {
                        // Save current input and go to most recent history entry
                        saved_input.clone_from(&self.input.value);
                        let new_idx = history.len() - 1;
                        self.input.value = history[new_idx].clone();
                        self.input.move_to_end();
                        *history_index = Some(new_idx);
                    }
                    Some(idx) => {
                        if idx > 0 {
                            // Move backward in history (toward older entries)
                            let new_idx = idx - 1;
                            self.input.value = history[new_idx].clone();
                            self.input.move_to_end();
                            *history_index = Some(new_idx);
                        }
                        // else: already at oldest, do nothing
                    }
                }

                return Ok(self.on_query_changed(trigger_key));
            }
            Redraw => return Ok(vec![Event::Clear.into()]),
            Reload(cmd) => {
                let expanded_cmd = match cmd {
                    Some(cmd) => self.expand_shell_cmd(cmd, true)?,
                    None => self.cmd.clone(),
                };
                let event = self.reload_event(expanded_cmd, trigger_key);
                self.item_list.clear_selection();
                return Ok(vec![event]);
            }
            RefreshCmd => {
                // Refresh the command (reload in interactive mode)
                if self.options.interactive {
                    let expanded_cmd = self.expand_shell_cmd(&self.cmd, true)?;
                    return Ok(vec![self.reload_event(expanded_cmd, trigger_key)]);
                }
            }
            RefreshPreview => {
                return Ok(vec![Event::RunPreview.into()]);
            }
            RestartMatcher => {
                self.restart_matcher(true);
            }
            RotateMode => {
                // Cycle through modes: fuzzy -> exact -> regex -> fuzzy
                if self.options.regex {
                    // regex -> fuzzy
                    self.options.regex = false;
                    self.options.exact = false;
                } else if self.options.exact {
                    // exact -> regex
                    self.options.exact = false;
                    self.options.regex = true;
                } else {
                    // fuzzy -> exact
                    self.options.exact = true;
                }
                self.matcher = Matcher::from_options(&self.options);
                self.restart_matcher(true);
            }
            ScrollLeft(n) => {
                self.item_list.manual_hscroll = self.item_list.manual_hscroll.saturating_sub(*n);
            }
            ScrollRight(n) => {
                self.item_list.manual_hscroll = self.item_list.manual_hscroll.saturating_add(*n);
            }
            SelectAll => {
                self.item_list.select_all();
                return Ok(self.on_selection_changed());
            }
            SelectRow(row) => {
                self.item_list.select_row(*row);
                return Ok(self.on_selection_changed());
            }
            Select => {
                self.item_list.select();
                return Ok(self.on_selection_changed());
            }
            SetCmd(cmd) => {
                // Command counterpart of `SetPreviewCmd`: swap the command
                // template (used by interactive mode and `refresh-cmd`) and
                // immediately re-run it.
                self.cmd.clone_from(cmd);
                self.options.cmd = Some(cmd.clone());
                let expanded_cmd = self.expand_shell_cmd(cmd, true)?;
                let event = self.reload_event(expanded_cmd, trigger_key);
                self.item_list.clear_selection();
                return Ok(vec![event]);
            }
            SetHeader(opt_header) => {
                opt_header.clone_into(&mut self.options.header);
                self.header = Header::from_options(&self.options, self.theme.clone());
                // Rebuild the layout template so that the header area is
                // included (or excluded) on the next render.
                self.layout_template = LayoutTemplate::from_options(&self.options, self.header.height());
            }
            SetPreviewCmd(cmd) => {
                self.options.preview = Some(cmd.to_owned());
                return Ok(vec![Event::RunPreview.into()]);
            }
            SetQuery(value) => {
                self.input.value = self.expand_cmd(value, false);
                self.input.move_to_end();
                return Ok(self.on_query_changed(trigger_key));
            }
            Toggle => {
                self.item_list.toggle();
                return Ok(self.on_selection_changed());
            }
            ToggleAll => {
                self.item_list.toggle_all();
                return Ok(self.on_selection_changed());
            }
            ToggleIn => {
                self.item_list.toggle();
                match self.item_list.direction {
                    TopToBottom => self.item_list.select_next(),
                    BottomToTop => self.item_list.select_previous(),
                }
                return Ok(self.on_selection_changed());
            }
            ToggleInteractive => {
                self.options.interactive = !self.options.interactive;
                self.input.switch_mode();
                self.restart_matcher(true);
            }
            ToggleOut => {
                self.item_list.toggle();
                match self.item_list.direction {
                    TopToBottom => self.item_list.select_previous(),
                    BottomToTop => self.item_list.select_next(),
                }
                return Ok(self.on_selection_changed());
            }
            TogglePreview => {
                self.options.preview_window.hidden = !self.options.preview_window.hidden;
                self.layout_template = LayoutTemplate::from_options(&self.options, self.header.height());
                self.needs_render();
            }
            TogglePreviewWrap => {
                self.preview.wrap = !self.preview.wrap;
                self.needs_render();
            }
            ToggleZoom => return Ok(vec![Event::ToggleZoom.into()]),
            ToggleSort => {
                self.options.no_sort = !self.options.no_sort;
                self.item_list.no_sort = self.options.no_sort;
                self.restart_matcher(true);
            }
            Unbind(spec) => {
                // Remove the bindings for one or more keys or action triggers.
                for trigger in crate::binds::split_top_level(spec, ',') {
                    match crate::binds::parse_key(trigger) {
                        Ok(parsed) => {
                            self.options.keymap.remove(&parsed);
                        }
                        Err(err) => match crate::binds::action_trigger_name(trigger) {
                            Some(name) => {
                                self.options.action_binds.remove(name);
                            }
                            None => debug!("Failed to unbind {trigger}: {err}"),
                        },
                    }
                }
            }
            UnixLineDiscard => {
                if !self.input.delete_to_beginning().is_empty() {
                    return Ok(self.on_query_changed(trigger_key));
                }
            }
            UnixWordRubout => {
                if !self.input.delete_backward_to_whitespace().is_empty() {
                    return Ok(self.on_query_changed(trigger_key));
                }
            }
            Up(n) => {
                match self.item_list.direction {
                    TopToBottom => self.item_list.scroll_by(-i32::from(*n)),
                    BottomToTop => self.item_list.scroll_by(i32::from(*n)),
                }
                return Ok(self.on_selection_changed());
            }
            Yank => {
                // Insert from yank register at cursor position
                self.input.insert_str(&self.yank_register);
                return Ok(self.on_query_changed(trigger_key));
            }
            Custom(cb) => {
                return cb
                    .call(self)
                    .map(|events| events.into_iter().map(QueuedEvent::from).collect())
                    .map_err(|e| eyre::eyre!("{}", e));
            }
        }
        Ok(Vec::default())
    }

    /// Returns the selected items as results
    pub fn results(&mut self) -> Vec<MatchedItem> {
        if self.options.filter.is_some() {
            let mut items = self.item_list.resolve_all();
            self.item_list.clear_items();
            items.retain(|item| !item.disabled());
            items
        } else if self.options.multi && !self.item_list.selection.is_empty() {
            self.item_list.selection.iter().cloned().collect()
        } else if let Some(sel) = self.item_list.selected() {
            vec![sel]
        } else {
            vec![]
        }
    }

    /// Whether the current query is shorter than `--min-query-length`, meaning no
    /// results should be produced yet.
    ///
    /// Always false when `--min-query-length` is unset, or under `--disabled`, where
    /// the input is not used as a query.
    #[must_use]
    pub fn query_below_min_length(&self) -> bool {
        self.options
            .min_query_length
            .is_some_and(|min| !self.options.disabled && self.input.value.chars().count() < min)
    }

    /// Restart the matcher to process items in the item pool.
    ///
    /// If `force` is true, the matcher will be restarted even if it's currently running.
    /// If `force` is false, the matcher will only be restarted if there are new items
    /// to process or if the previous matcher has completed.
    pub fn restart_matcher(&mut self, force: bool) {
        // Check if query meets minimum length requirement
        if self.query_below_min_length() {
            // Query is too short, clear items and don't run matcher
            self.matcher_control.kill();
            self.matcher_control = MatcherControl::default();
            self.result_pending = false;
            self.result_revision += 1;
            self.item_list.matcher_generation.fetch_add(1, Ordering::AcqRel);
            self.item_list
                .processed_items
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            self.matcher.clear_results();
            self.item_list.clear_items();
            self.matched_query = None;
            return;
        }

        // In interactive mode, use empty query so all items are shown
        // The input contains the command to execute, not a filter query
        let query: &str = if self.options.disabled || self.options.interactive {
            ""
        } else {
            &self.input
        };
        // An incremental run (new items only) merges into the current results:
        // if the query changed since they were computed (debounced restart still
        // pending), the old results are wrong, so match everything again.
        let force = force || self.matched_query.as_deref() != Some(query);

        let matcher_stopped = self.matcher_control.stopped();
        if force || (matcher_stopped && self.item_pool.num_not_taken() > 0) {
            // A cancelled batch can take items without publishing its matches.
            let force = force || self.matcher_control.cancelled();
            trace!("restarting matcher, force={force}");
            // Reset debounce timer on any restart to prevent interference
            self.last_matcher_restart = std::time::Instant::now();
            self.pending_matcher_restart = false;
            self.matcher_control.kill();
            // record matcher start time for statusline spinner/progress
            self.matcher_timer = std::time::Instant::now();
            if force {
                self.matched_query = Some(query.to_owned());
            }
            let item_pool = self.item_pool.clone();
            let thread_pool = &self.matcher_pool;
            let no_sort = self.options.no_sort;

            if force {
                self.item_pool.reset();
            }

            let generation = if force {
                self.item_list.matcher_generation.fetch_add(1, Ordering::AcqRel) + 1
            } else {
                self.item_list.matcher_generation.load(Ordering::Acquire)
            };

            let merge_strategy = if force {
                MergeStrategy::Replace
            } else if no_sort && self.options.tac {
                MergeStrategy::Prepend
            } else if no_sort {
                MergeStrategy::Append
            } else {
                MergeStrategy::SortedMerge
            };

            self.matcher_control = self.matcher.run(
                query,
                &item_pool,
                thread_pool,
                self.item_list.processed_items.clone(),
                merge_strategy,
                no_sort,
                self.options.tac,
                generation,
                self.item_list.matcher_generation.clone(),
                self.needs_render.clone(),
            );
            // A new search is in flight; arm the `result`/`zero`/`one` events to
            // fire once it completes and its results are rendered.
            self.result_pending = true;
            self.result_revision += 1;
            self.memory_released = false;
        }
    }

    fn yank(&mut self, contents: String) {
        self.yank_register = contents;
    }

    /// Expand a shell command, rejecting line breaks that CMD cannot safely quote.
    pub(crate) fn expand_shell_cmd(&self, cmd: &str, quote_args: bool) -> Result<String> {
        let expanded = self.expand_cmd(cmd, quote_args);
        if cfg!(windows) && expanded.contains(['\r', '\n']) {
            bail!("CMD command expansion cannot contain CR or LF");
        }
        Ok(expanded)
    }

    /// Expand placeholders in a command string with current app state.
    /// Replaces {}, {q}, {cq}, {n}, {+}, {+n}, {*}, and field patterns.
    ///
    /// Note: in command mode, the replstr is replaced by the current query
    #[must_use]
    pub fn expand_cmd(&self, cmd: &str, quote_args: bool) -> String {
        util::expand_template(
            cmd,
            &self.options.delimiter,
            &self.options.replstr,
            &self.item_list.selection.iter(),
            self.item_list.selected().as_ref(),
            || {
                let mut items = self.item_list.resolve_all();
                items.retain(|item| !item.disabled());
                items
            },
            &self.input.value,
            &self.input.value,
            quote_args,
        )
    }

    fn reload_event(&mut self, command: String, trigger_key: Option<KeyEvent>) -> QueuedEvent {
        // A queued reload supersedes this result before it starts a new reader.
        self.result_revision += 1;
        self.result_pending = false;
        let mut event = QueuedEvent::from(Event::Reload(command));
        event.child_env = Some(self.child_env_snapshot(trigger_key));
        event
    }

    /// Environment variables skim exports to its child processes (preview,
    /// execute, execute-silent, reload).
    ///
    /// This mirrors the variables fzf exports to its child processes, under
    /// both a `SKIM_` and an `FZF_` prefix. Item text is ANSI-stripped so it
    /// matches what `{}` expands to. Like fzf, some variables are omitted when
    /// they do not apply: `CURRENT_ITEM` when there is no current item,
    /// `NTH`/`WITH_NTH` when unset, `WRAP` when wrapping is off, and the
    /// `PREVIEW_*` group when no preview is configured.
    ///
    /// `LINES`/`COLUMNS` come from the last rendered area (see
    /// [`Self::term_area`]). Values containing a NUL byte, or longer than
    /// [`MAX_ENV_VALUE_BYTES`], are omitted because `exec(2)` cannot carry them
    /// and a failure would break the child spawn.
    #[must_use]
    pub fn child_env(&self) -> Vec<(String, String)> {
        self.child_env_for_key(None)
    }

    fn child_env_for_key(&self, trigger_key: Option<KeyEvent>) -> Vec<(String, String)> {
        // The list length, used to clamp `POS` the way fzf does.
        let item_count = self.item_list.len();
        let mut vars: Vec<(&str, String)> = vec![
            ("QUERY", self.input.value.clone()),
            ("POS", (self.item_list.current + 1).min(item_count).to_string()),
            ("TOTAL_COUNT", self.item_pool.len().to_string()),
            ("MATCH_COUNT", self.matcher_control.total_matches().to_string()),
            ("SELECT_COUNT", self.item_list.selection.len().to_string()),
            ("LINES", self.term_area.height.to_string()),
            ("COLUMNS", self.term_area.width.to_string()),
            // `Default` lays the list out bottom-up (fzf's "up").
            (
                "DIRECTION",
                match self.options.layout {
                    TuiLayout::Default => "up",
                    TuiLayout::Reverse | TuiLayout::ReverseList => "down",
                }
                .to_string(),
            ),
            // skim only has enabled/disabled; fzf's "hidden" (`--no-input`) is
            // parsed but not implemented, so the input is enabled in practice.
            (
                "INPUT_STATE",
                if self.options.disabled { "disabled" } else { "enabled" }.to_string(),
            ),
            ("PROMPT", self.input.prompt.clone()),
            ("POINTER", self.options.selector_icon.clone()),
            ("ACTION", self.last_action.clone().unwrap_or_default()),
            (
                "KEY",
                trigger_key
                    .as_ref()
                    .map(crate::binds::key_name)
                    .or_else(|| self.last_key.clone())
                    .unwrap_or_default(),
            ),
        ];
        if let Some(item) = self.item_list.selected() {
            vars.push(("CURRENT_ITEM", strip_ansi_text(&item.output())));
        }
        // Join lazily and stop as soon as the value is too large to export:
        // `--select-all` on a huge list must not strip every item first. The
        // variable is omitted entirely rather than truncated.
        let mut joined = String::new();
        let mut too_large = false;
        for (index, item) in self.item_list.selection.iter().enumerate() {
            if index > 0 {
                joined.push('\n');
            }
            joined.push_str(&strip_ansi_text(&item.output()));
            if joined.len() > MAX_ENV_VALUE_BYTES {
                too_large = true;
                break;
            }
        }
        if !too_large {
            vars.push(("SELECTED_ITEMS", joined));
        }
        if !self.options.nth.is_empty() {
            vars.push(("NTH", self.options.nth.join(",")));
        }
        if !self.options.with_nth.is_empty() {
            vars.push(("WITH_NTH", self.options.with_nth.join(",")));
        }
        if self.options.wrap_items {
            // skim only implements character wrapping.
            vars.push(("WRAP", "char".to_string()));
        }
        if self.options.preview.is_some() || self.options.preview_fn.is_some() {
            let preview_area = self.layout.preview_area;
            vars.push(("PREVIEW_LINES", self.preview.rows.to_string()));
            vars.push(("PREVIEW_COLUMNS", self.preview.cols.to_string()));
            vars.push(("PREVIEW_TOP", preview_area.map_or(0, |a| a.y).to_string()));
            vars.push(("PREVIEW_LEFT", preview_area.map_or(0, |a| a.x).to_string()));
        }

        let mut env = Vec::with_capacity(vars.len() * 2);
        for (name, value) in &vars {
            // `exec(2)` cannot carry a NUL byte, and one oversized value can
            // exhaust the environment size limit and break every child command.
            // Omit such values (like fzf does for FZF_CURRENT_ITEM) instead of
            // making the child fail to spawn.
            if value.contains('\0') || value.len() > MAX_ENV_VALUE_BYTES {
                continue;
            }
            env.push((format!("SKIM_{name}"), value.clone()));
            env.push((format!("FZF_{name}"), value.clone()));
        }
        env
    }

    /// The state variable names that [`Self::child_env`] omits from the current
    /// snapshot, in both prefixes.
    ///
    /// A skipped pair does not unset an inherited variable, so spawn paths must
    /// remove these names: otherwise a child of a skim started inside fzf would
    /// still see the enclosing process's `FZF_CURRENT_ITEM` and friends.
    #[must_use]
    pub fn child_env_unset(&self) -> Vec<String> {
        self.child_env_snapshot(None).1
    }

    /// Build exported values and omitted names from the same state snapshot.
    pub(crate) fn child_env_snapshot(&self, trigger_key: Option<KeyEvent>) -> ChildEnv {
        let exported = self.child_env_for_key(trigger_key);
        let unset = Self::child_env_names()
            .into_iter()
            .filter(|name| !exported.iter().any(|(set, _)| set == name))
            .collect();
        (exported, unset)
    }

    /// Every state variable name [`Self::child_env`] can export, in both prefixes.
    #[must_use]
    pub fn child_env_names() -> Vec<String> {
        [
            "QUERY",
            "SELECTED_ITEMS",
            "POS",
            "TOTAL_COUNT",
            "MATCH_COUNT",
            "SELECT_COUNT",
            "LINES",
            "COLUMNS",
            "DIRECTION",
            "INPUT_STATE",
            "PROMPT",
            "POINTER",
            "ACTION",
            "KEY",
            "CURRENT_ITEM",
            "NTH",
            "WITH_NTH",
            "WRAP",
            "PREVIEW_LINES",
            "PREVIEW_COLUMNS",
            "PREVIEW_TOP",
            "PREVIEW_LEFT",
        ]
        .into_iter()
        .flat_map(|name| [format!("SKIM_{name}"), format!("FZF_{name}")])
        .collect()
    }

    /// Restart matcher with debouncing to avoid excessive restarts during rapid typing
    fn restart_matcher_debounced(&mut self) {
        const DEBOUNCE_MS: u64 = 10;

        if self.options.disabled {
            return;
        }

        // If enough time has passed since last restart, restart immediately
        if self.last_matcher_restart.elapsed().as_millis() > u128::from(DEBOUNCE_MS) {
            debug!("restart_matcher_debounced: true");
            self.restart_matcher(true);
        } else {
            debug!("restart_matcher_debounced: false");
            self.pending_matcher_restart = true;
        }
    }

    /// Returns the border-adjusted inner rect of the list area.
    fn list_inner_area(&self) -> ratatui::layout::Rect {
        let list_area = self.layout.list_area;
        if self.options.border.is_some() {
            ratatui::layout::Rect {
                x: list_area.x + 1,
                y: list_area.y + 1,
                width: list_area.width.saturating_sub(2),
                height: list_area.height.saturating_sub(2),
            }
        } else {
            list_area
        }
    }

    /// Returns the inner rect of the list area and the x column of the scrollbar, but only
    /// when the scrollbar is actually rendered (config enabled and items overflow the area).
    fn scrollbar_column(&self) -> Option<(ratatui::layout::Rect, u16)> {
        let inner = self.list_inner_area();
        let available_rows = inner.height as usize;
        if inner.width == 0 || self.item_list.scrollbar_thumb.is_empty() || self.item_list.len() <= available_rows {
            return None;
        }
        Some((inner, inner.x + inner.width - 1))
    }

    /// Scroll based on a mouse position
    fn scroll(&mut self, mouse_pos: ratatui::layout::Position) {
        let inner = self.list_inner_area();
        let track_height = inner.height as usize;
        let total = self.item_list.len();
        let click_row = usize::from(mouse_pos.y).saturating_sub(inner.y.into());
        self.item_list.current = click_row * total / track_height;
    }

    /// Handle mouse events
    fn handle_mouse(&mut self, mouse_event: MouseEvent) -> Result<Vec<QueuedEvent>> {
        let mouse_pos = ratatui::layout::Position {
            x: mouse_event.column,
            y: mouse_event.row,
        };
        trace!("Got mouse event {mouse_event:?}");

        let old_current = self.item_list.current;
        let mut double_click = false;

        match mouse_event.kind {
            MouseEventKind::ScrollUp => {
                // Check if mouse is over preview area
                if let Some(preview_area) = self.layout.preview_area
                    && preview_area.contains(mouse_pos)
                {
                    // Scroll preview up
                    return self.handle_action(&Action::PreviewUp(3), None);
                }
                // Otherwise scroll item list up
                self.needs_render();
                return self.handle_action(&Action::Up(1), None);
            }
            MouseEventKind::ScrollDown => {
                // Check if mouse is over preview area
                if let Some(preview_area) = self.layout.preview_area
                    && preview_area.contains(mouse_pos)
                {
                    // Scroll preview down
                    return self.handle_action(&Action::PreviewDown(3), None);
                }
                // Otherwise scroll item list down
                self.needs_render();
                return self.handle_action(&Action::Down(1), None);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let now = std::time::Instant::now();
                double_click = now.duration_since(self.last_left_click) <= DOUBLE_CLICK_INTERVAL;
                self.last_left_click = now;

                if let Some((inner, scrollbar_col)) = self.scrollbar_column()
                    && mouse_pos.x == scrollbar_col
                    && inner.contains(mouse_pos)
                {
                    // Click landed on the scrollbar — start a scrub session.
                    self.scroll(mouse_pos);
                    self.currently_scrolling = true;
                } else {
                    // Click landed on the item list — move the cursor to that item.
                    self.currently_scrolling = false;
                    let inner = self.list_inner_area();
                    if inner.contains(mouse_pos) {
                        let row = (mouse_pos.y - inner.y) as usize;
                        if let Some(idx) = self.item_list.item_at_visual_row(row) {
                            self.item_list.current = idx;
                        }
                    }
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.currently_scrolling {
                    self.scroll(mouse_pos);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if self.currently_scrolling {
                    self.currently_scrolling = false;
                }
            }
            _ => {
                // Ignore other mouse events for now
            }
        }

        self.needs_render();

        let mut events = if self.item_list.current == old_current {
            Vec::new()
        } else {
            self.on_selection_changed()
        };
        if double_click {
            events.push(Event::Key(SkimEvent::DoubleClick.into()).into());
        }
        Ok(events)
    }
    fn toggle_spinner(&mut self) {
        self.show_spinner = !self.show_spinner;
        self.spinner_last_change = std::time::Instant::now();
        self.needs_render.store(true, Ordering::Relaxed);
    }
}
