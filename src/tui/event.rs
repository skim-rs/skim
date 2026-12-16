use std::sync::Arc;

use crossterm::event::{KeyEvent, MouseEvent};

pub use super::actions::{Action, ActionCallback, parse_action};

pub(crate) type ChildEnv = (Vec<(String, String)>, Vec<String>);

/// A condition checked immediately before dispatching a queued event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventGuard {
    /// Drop the event if a newer result revision has replaced this one.
    CurrentResult(usize),
}

/// An event and its dispatch requirements.
#[derive(Clone, Debug)]
pub struct QueuedEvent {
    /// The event to dispatch.
    pub data: Event,
    /// A condition that must still hold when dispatch starts.
    pub guard: Option<EventGuard>,
    /// The real key that triggered this work, if known.
    pub trigger_key: Option<KeyEvent>,
    pub(crate) child_env: Option<ChildEnv>,
    pub(super) defer: bool,
}

impl From<Event> for QueuedEvent {
    fn from(data: Event) -> Self {
        Self {
            data,
            guard: None,
            trigger_key: None,
            child_env: None,
            defer: false,
        }
    }
}

impl QueuedEvent {
    /// Require a condition at dispatch time.
    #[must_use]
    pub fn guarded_by(mut self, guard: EventGuard) -> Self {
        self.guard = Some(guard);
        self
    }

    /// Carry the originating key through to dispatch.
    #[must_use]
    pub fn with_trigger_key(mut self, key: Option<KeyEvent>) -> Self {
        self.trigger_key = key;
        self
    }

    /// Move to the back of the queue once, before checking the guard.
    #[must_use]
    pub fn deferred(mut self) -> Self {
        self.defer = true;
        self
    }
}

/// Events that can occur during skim's execution
#[derive(Clone, Debug)]
pub enum Event {
    /// Quit the application
    Quit,
    /// An error occurred
    Error(String),
    /// Close the application
    Close,
    /// Timer tick event
    Tick,
    /// Render the UI
    Render,
    /// A key was pressed
    Key(KeyEvent),
    /// Text was pasted (bracketed paste)
    Paste(String),
    /// A mouse event occurred
    Mouse(MouseEvent),
    /// Preview content is ready to display
    PreviewReady,
    /// Invalid input received
    InvalidInput,
    /// An action was triggered
    Action(Action),
    /// Append items to the pool
    AppendItems(Vec<Arc<dyn crate::SkimItem>>),
    /// Clear all items
    ClearItems,
    /// Clear the screen
    Clear,
    /// Heartbeat event
    Heartbeat,
    /// Run the preview command
    RunPreview,
    /// Run a command in the foreground, handing it the terminal
    ///
    /// Carries the already-expanded command line. Handled by the TUI event
    /// loop (which has access to the [`Tui`](crate::tui::Tui)) rather than by
    /// `handle_action`, because running a foreground process requires
    /// suspending skim's own input reader and toggling terminal modes. Also
    /// carries the environment pairs to export and the names to unset, captured
    /// when the action was dispatched.
    RunExecute(String, Vec<(String, String)>, Vec<String>),
    /// Redraw the screen
    Redraw,
    /// Switch between the `--height` area and the full screen
    ToggleZoom,
    /// Reload with a new command
    Reload(String),
    /// Terminal was resized to (columns, rows)
    Resize(u16, u16),
}
