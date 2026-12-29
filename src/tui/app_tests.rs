//! Unit tests for [`super::App`].
//!
//! These exercise the backend-free state transitions in `App` — primarily
//! `handle_action`, `handle_key`, query/preview helpers and the matcher restart
//! logic — without spinning up a real terminal backend.  Tests that need a
//! `Tui<B>` (rendering, preview spawning) live in the insta snapshot suite
//! under `tests/`.
//!
//! `App` has private fields and cannot be built with a struct literal from
//! here, so tests mutate fields after `App::default()`.
#![allow(clippy::field_reassign_with_default, clippy::needless_pass_by_value)]

use std::sync::Arc;

use super::*;
use crate::tui::actions::Action;
use crate::tui::event::Event;
use crate::tui::layout::LayoutTemplate;
use crate::tui::statusline::InfoDisplay;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn past_instant(dur: std::time::Duration) -> std::time::Instant {
    std::time::Instant::now()
        .checked_sub(dur)
        .unwrap_or_else(std::time::Instant::now)
}

/// Builds an app with items in its pool and display list.
fn app_with_items(items: &[&str]) -> App {
    let mut app = App::default();
    app.item_list.set_test_items(&app.item_pool, items);
    app.item_list.height = 10;
    app
}

/// Convenience: run an action and return the emitted events.
fn act(app: &mut App, action: Action) -> Vec<Event> {
    app.handle_action(&action, None)
        .expect("handle_action failed")
        .into_iter()
        .map(|event| event.data)
        .collect()
}

#[test]
fn load_waits_until_all_items_are_consumed() {
    let mut app = App::default();
    app.reader_done = true;
    app.item_pool.append(vec![Arc::new("item".to_string())]);

    assert!(app.poll_completion_events().is_empty());

    assert_eq!(app.item_pool.take().len(), 1);
    assert!(
        app.poll_completion_events()
            .iter()
            .any(|event| matches!(&event.data, Event::Key(key) if *key == SkimEvent::Load.key_event()))
    );
    assert!(app.poll_completion_events().is_empty());
}

#[test]
fn memory_is_released_once_all_items_are_matched() {
    let mut app = App::default();
    app.reader_done = true;
    app.item_pool.append(vec![Arc::new("item".to_string())]);
    app.poll_completion_events();
    assert!(!app.memory_released, "an item is not matched yet");

    app.item_pool.take();
    app.poll_completion_events();
    assert!(app.memory_released);
}

#[test]
fn last_batch_can_finish_before_reader_eof() {
    for (items, bind) in [
        (vec![], "zero:accept"),
        (vec![Arc::new("a".to_string()) as Arc<dyn SkimItem>], "one:accept"),
    ] {
        let mut app = App::default();
        let mut tui = test_tui();
        app.options.no_sort = true;
        app.matcher = Matcher::from_options(&app.options);
        act(&mut app, Action::Bind(bind.to_string()));
        app.item_pool.append(items);
        app.restart_matcher(true);
        app.handle_event(&mut tui, &Event::Heartbeat).unwrap();
        while let Ok(event) = tui.try_next() {
            app.handle_queued_event(&mut tui, event).unwrap();
        }
        assert!(!app.result_pending);
        assert!(!app.should_quit);

        app.reader_done = true;
        app.handle_event(&mut tui, &Event::Heartbeat).unwrap();
        while let Ok(event) = tui.try_next() {
            app.handle_queued_event(&mut tui, event).unwrap();
        }
        assert!(app.should_quit);
        assert!(app.zero_or_one_pending.is_none());
    }
}

#[test]
fn incremental_matches_report_the_full_count() {
    for (query, last_item, expected) in [("a", "a3", "3"), ("a", "zzz", "2"), ("", "a3", "3")] {
        let mut app = App::default();
        app.input.value = query.to_string();
        app.item_pool
            .append(vec![Arc::new("a1".to_string()), Arc::new("a2".to_string())]);
        app.restart_matcher(false);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !app.matcher_control.stopped() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }

        app.reader_done = true;
        app.item_pool.append(vec![Arc::new(last_item.to_string())]);
        app.restart_matcher(false);
        while !app.matcher_control.stopped() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(app.matcher_control.total_matches().to_string(), expected);
        for name in ["SKIM_MATCH_COUNT", "FZF_MATCH_COUNT"] {
            assert!(
                app.child_env()
                    .iter()
                    .any(|(key, value)| key == name && value == expected)
            );
        }
        app.poll_completion_events();
        assert!(app.zero_or_one_pending.is_none());
    }
}

#[test]
fn incremental_pool_fast_path_reports_the_full_count() {
    let mut app = App::default();
    app.options.no_sort = true;
    app.matcher = Matcher::from_options(&app.options);
    for (batch, total) in [("a", 1), ("b", 2)] {
        app.item_pool.append(vec![Arc::new(batch.to_string())]);
        app.restart_matcher(false);
        assert!(app.matcher_control.stopped());
        let pending = app.item_list.take_processed().unwrap();
        assert_eq!(pending.all.unwrap().len, total);
        assert_eq!(app.matcher_control.total_matches(), total);
        let env = app.child_env();
        for name in ["SKIM_MATCH_COUNT", "FZF_MATCH_COUNT"] {
            assert!(env.contains(&(name.to_string(), total.to_string())));
        }
    }
}

#[test]
fn cancel_disarms_pending_match_events() {
    let mut app = App::default();
    app.options.no_sort = true;
    app.matcher = Matcher::from_options(&app.options);
    app.item_pool.append(vec![Arc::new("item".to_string())]);
    app.restart_matcher(false);
    app.reader_done = true;
    assert!(app.matcher_control.stopped());
    assert_eq!(app.matcher_control.total_matches(), 1);
    assert!(app.result_pending);

    act(&mut app, Action::Cancel);
    assert!(
        !app.poll_completion_events()
            .iter()
            .any(|event| { matches!(&event.data, Event::Key(key) if *key == SkimEvent::Result.key_event()) })
    );
    assert!(app.zero_or_one_pending.is_none());
}

#[test]
fn next_batch_reclaims_items_from_a_cancelled_batch() {
    let mut app = App::default();
    app.item_pool.append(vec![Arc::new("first".to_string())]);
    app.restart_matcher(false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app.matcher_control.stopped() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    app.item_pool.append(vec![Arc::new("claimed".to_string())]);
    assert_eq!(app.item_pool.take_indices().len(), 1);
    act(&mut app, Action::Cancel);
    app.item_pool.append(vec![Arc::new("last".to_string())]);
    app.restart_matcher(false);
    while !app.matcher_control.stopped() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(app.matcher_control.get_num_processed(), 3);
    assert_eq!(app.matcher_control.total_matches(), 3);
}

#[test]
fn add_char_updates_query_and_emits_events() {
    let mut app = App::default();
    let events = act(&mut app, Action::AddChar('x'));
    assert_eq!(app.input.value, "x");
    // on_query_changed emits a `change` event key (SkimEvent::Change) and a RunPreview
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Key(key) if *key == crate::binds::SkimEvent::Change.key_event()))
    );
    assert!(events.iter().any(|e| matches!(e, Event::RunPreview)));
}

#[test]
fn cursor_movement_actions() {
    let mut app = App::default();
    app.input.value = "hello".to_string();
    app.input.move_to_end();

    act(&mut app, Action::BeginningOfLine);
    assert_eq!(app.input.cursor_pos, 0);

    act(&mut app, Action::EndOfLine);
    assert_eq!(app.input.cursor_pos as usize, "hello".len());

    act(&mut app, Action::BackwardChar);
    assert_eq!(app.input.cursor_pos as usize, "hello".len() - 1);

    act(&mut app, Action::ForwardChar);
    assert_eq!(app.input.cursor_pos as usize, "hello".len());

    act(&mut app, Action::BackwardWord);
    assert_eq!(app.input.cursor_pos, 0);

    act(&mut app, Action::ForwardWord);
    assert_eq!(app.input.cursor_pos as usize, "hello".len());
}

#[test]
fn delete_actions_change_query() {
    let mut app = App::default();
    app.input.value = "abc".to_string();
    app.input.move_to_end();

    let events = act(&mut app, Action::BackwardDeleteChar);
    assert_eq!(app.input.value, "ab");
    assert!(events.iter().any(|e| matches!(e, Event::RunPreview)));

    act(&mut app, Action::BeginningOfLine);
    act(&mut app, Action::DeleteChar);
    assert_eq!(app.input.value, "b");
}

#[test]
fn backward_delete_char_eof_quits_on_empty() {
    let mut app = App::default();
    let events = act(&mut app, Action::BackwardDeleteCharEof);
    assert!(app.should_quit);
    assert!(events.is_empty());
}

#[test]
fn delete_char_eof_quits_on_empty() {
    let mut app = App::default();
    let events = act(&mut app, Action::DeleteCharEof);
    assert!(app.should_quit);
    assert!(events.is_empty());
}

#[test]
fn kill_line_and_word_fill_yank_register() {
    // KillLine from the start of the line removes everything to the right and
    // stores it in the yank register.
    let mut app = App::default();
    app.input.value = "foo bar".to_string();
    act(&mut app, Action::BeginningOfLine);
    act(&mut app, Action::KillLine);
    assert_eq!(app.input.value, "");
    assert_eq!(app.yank_register, "foo bar");

    // BackwardKillWord removes the word before the cursor into the register.
    let mut app = App::default();
    app.input.value = "foo bar".to_string();
    app.input.move_to_end();
    act(&mut app, Action::BackwardKillWord);
    assert_eq!(app.input.value, "foo ");
    assert_eq!(app.yank_register, "bar");
}

#[test]
fn yank_inserts_register_contents() {
    let mut app = App::default();
    app.yank_register = "pasted".to_string();
    act(&mut app, Action::Yank);
    assert_eq!(app.input.value, "pasted");
}

#[test]
fn unix_line_discard_and_word_rubout() {
    let mut app = App::default();
    app.input.value = "hello world".to_string();
    app.input.move_to_end();
    act(&mut app, Action::UnixWordRubout);
    assert!(app.input.value.starts_with("hello"));
    assert!(!app.input.value.ends_with("world"));

    act(&mut app, Action::UnixLineDiscard);
    assert_eq!(app.input.value, "");
}

#[test]
fn abort_and_accept_quit() {
    let mut app = App::default();
    act(&mut app, Action::Abort);
    assert!(app.should_quit);

    let mut app = App::default();
    act(&mut app, Action::Accept(None));
    assert!(app.should_quit);
}

#[test]
fn navigation_actions_emit_selection_changed() {
    let mut app = app_with_items(&["a", "b", "c", "d"]);
    for action in [
        Action::Down(1),
        Action::Up(1),
        Action::First,
        Action::Last,
        Action::Top,
        Action::PageDown(1),
        Action::PageUp(1),
        Action::HalfPageDown(1),
        Action::HalfPageUp(1),
    ] {
        let events = act(&mut app, action);
        assert!(events.iter().any(|e| matches!(e, Event::RunPreview)));
    }
}

#[test]
fn selection_actions() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.multi = true;

    act(&mut app, Action::SelectAll);
    assert_eq!(app.item_list.selection.len(), 3);

    act(&mut app, Action::DeselectAll);
    assert!(app.item_list.selection.is_empty());

    act(&mut app, Action::Select);
    assert_eq!(app.item_list.selection.len(), 1);

    // Toggle on the same (already-selected) current row removes it.
    act(&mut app, Action::Toggle);
    assert!(app.item_list.selection.is_empty());

    // ToggleAll from an empty selection selects everything.
    act(&mut app, Action::ToggleAll);
    assert_eq!(app.item_list.selection.len(), 3);
    act(&mut app, Action::ToggleAll);
    assert!(app.item_list.selection.is_empty());

    // SelectRow targets a specific index regardless of the cursor.
    act(&mut app, Action::SelectRow(2));
    assert_eq!(app.item_list.selection.len(), 1);
    app.item_list.clear_selection();

    // Start from a middle row so the cursor can move in either layout direction.
    app.item_list.current = 1;
    // ToggleIn toggles the current row then advances the cursor.
    act(&mut app, Action::ToggleIn);
    assert_eq!(app.item_list.selection.len(), 1);
    // ToggleOut toggles the (now different) current row, selecting a second item.
    act(&mut app, Action::ToggleOut);
    assert_eq!(app.item_list.selection.len(), 2);
}

#[test]
fn append_and_select_grows_list() {
    let mut app = app_with_items(&["a"]);
    app.input.value = "new-item".to_string();
    let before = app.item_list.len();
    act(&mut app, Action::AppendAndSelect);
    assert_eq!(app.item_list.len(), before + 1);
    assert!(!app.item_list.selection.is_empty());
}

#[test]
fn append_and_select_does_not_select_header_line() {
    let options = crate::options::SkimOptionsBuilder::default()
        .header_lines(1usize)
        .build()
        .unwrap();
    let mut app = App::default();
    app.item_pool = Arc::new(ItemPool::from_options(&options));
    app.input.value = "header".to_string();
    act(&mut app, Action::AppendAndSelect);
    // The line fills the header slot: it is not listed or selected.
    assert_eq!(app.item_pool.reserved().len(), 1);
    assert!(app.item_list.is_empty());
    assert!(app.item_list.selection.is_empty());

    app.input.value = "item".to_string();
    act(&mut app, Action::AppendAndSelect);
    assert_eq!(app.item_list.len(), 1);
    let selected: Vec<_> = app
        .item_list
        .selection
        .iter()
        .map(|i| (i.index, i.text().into_owned()))
        .collect();
    assert_eq!(selected, [(0, "item".to_owned())]);
}

#[test]
fn scroll_actions_change_hscroll() {
    let mut app = app_with_items(&["a"]);
    act(&mut app, Action::ScrollRight(5));
    assert_eq!(app.item_list.manual_hscroll, 5);
    act(&mut app, Action::ScrollLeft(2));
    assert_eq!(app.item_list.manual_hscroll, 3);
}

#[test]
fn preview_scroll_actions() {
    let mut app = App::default();
    for action in [
        Action::PreviewUp(1),
        Action::PreviewDown(1),
        Action::PreviewLeft(1),
        Action::PreviewRight(1),
        Action::PreviewPageUp(1),
        Action::PreviewPageDown(1),
    ] {
        // None of these should error or emit events.
        let events = act(&mut app, action);
        assert!(events.is_empty());
    }
}

#[test]
fn toggle_preview_and_wrap() {
    let mut app = App::default();
    let before = app.options.preview_window.hidden;
    act(&mut app, Action::TogglePreview);
    assert_ne!(app.options.preview_window.hidden, before);

    let wrap_before = app.preview.wrap;
    act(&mut app, Action::TogglePreviewWrap);
    assert_ne!(app.preview.wrap, wrap_before);
}

#[test]
fn toggle_sort_and_interactive() {
    let mut app = App::default();
    let sort_before = app.options.no_sort;
    act(&mut app, Action::ToggleSort);
    assert_ne!(app.options.no_sort, sort_before);
    assert_eq!(app.item_list.no_sort, app.options.no_sort);

    let inter_before = app.options.interactive;
    act(&mut app, Action::ToggleInteractive);
    assert_ne!(app.options.interactive, inter_before);
}

#[test]
fn rotate_mode_cycles_fuzzy_exact_regex() {
    let mut app = App::default();
    assert!(!app.options.exact && !app.options.regex);
    act(&mut app, Action::RotateMode); // fuzzy -> exact
    assert!(app.options.exact && !app.options.regex);
    act(&mut app, Action::RotateMode); // exact -> regex
    assert!(!app.options.exact && app.options.regex);
    act(&mut app, Action::RotateMode); // regex -> fuzzy
    assert!(!app.options.exact && !app.options.regex);
}

#[test]
fn set_query_and_header_and_preview_cmd() {
    let mut app = App::default();
    act(&mut app, Action::SetQuery("hello".to_string()));
    assert_eq!(app.input.value, "hello");

    act(&mut app, Action::SetHeader(Some("a header".to_string())));
    assert_eq!(app.options.header.as_deref(), Some("a header"));

    let events = act(&mut app, Action::SetPreviewCmd("echo hi".to_string()));
    assert_eq!(app.options.preview.as_deref(), Some("echo hi"));
    assert!(events.iter().any(|e| matches!(e, Event::RunPreview)));
}

#[test]
fn clear_screen_and_redraw_emit_clear() {
    let mut app = App::default();
    assert!(matches!(act(&mut app, Action::ClearScreen).as_slice(), [Event::Clear]));
    assert!(matches!(act(&mut app, Action::Redraw).as_slice(), [Event::Clear]));
}

#[test]
fn refresh_preview_emits_run_preview() {
    let mut app = App::default();
    assert!(matches!(
        act(&mut app, Action::RefreshPreview).as_slice(),
        [Event::RunPreview]
    ));
}

#[test]
fn refresh_cmd_reloads_in_interactive_mode() {
    let mut app = App::default();
    app.options.interactive = true;
    app.cmd = "ls".to_string();
    let events = act(&mut app, Action::RefreshCmd);
    assert!(events.iter().any(|e| matches!(e, Event::Reload(_))));

    // Non-interactive: no events.
    let mut app = App::default();
    assert!(act(&mut app, Action::RefreshCmd).is_empty());
}

#[test]
fn set_cmd_replaces_command_and_reloads() {
    let mut app = app_with_items(&["a", "b"]);
    app.options.multi = true;
    app.cmd = "ls".to_string();
    act(&mut app, Action::SelectAll);
    assert!(!app.item_list.selection.is_empty());

    let events = act(&mut app, Action::SetCmd("find .".to_string()));

    // The command template is swapped, both on the app and in the options, so
    // `refresh-cmd` and interactive mode pick it up too.
    assert_eq!(app.cmd, "find .");
    assert_eq!(app.options.cmd.as_deref(), Some("find ."));
    // The previous results are gone, so their selection must not survive.
    assert!(app.item_list.selection.is_empty());
    assert!(
        matches!(events.as_slice(), [Event::Reload(cmd)] if cmd == "find ."),
        "expected a single reload of the new command, got {events:?}"
    );
}

#[test]
fn set_cmd_expands_placeholders_in_the_reloaded_command() {
    let mut app = app_with_items(&["a"]);
    app.input.value = "myquery".to_string();

    let events = act(&mut app, Action::SetCmd("grep {q}".to_string()));

    // The stored template keeps the placeholder, only the emitted command is expanded.
    assert_eq!(app.cmd, "grep {q}");
    let [Event::Reload(cmd)] = events.as_slice() else {
        panic!("expected a reload event, got {events:?}");
    };
    assert!(cmd.contains("myquery"), "expected the query in `{cmd}`");
    assert!(!cmd.contains("{q}"), "expected `{{q}}` to be expanded in `{cmd}`");
}

#[test]
fn set_cmd_is_picked_up_by_refresh_cmd() {
    let mut app = App::default();
    app.options.interactive = true;
    app.cmd = "ls".to_string();

    act(&mut app, Action::SetCmd("find .".to_string()));
    let events = act(&mut app, Action::RefreshCmd);

    assert!(
        matches!(events.as_slice(), [Event::Reload(cmd)] if cmd == "find ."),
        "refresh-cmd should re-run the command set by set-cmd, got {events:?}"
    );
}

#[test]
fn reload_actions_emit_reload() {
    let mut app = app_with_items(&["a"]);
    app.cmd = "ls".to_string();
    let events = act(&mut app, Action::Reload(None));
    assert!(matches!(events.as_slice(), [Event::Reload(cmd)] if cmd == "ls"));

    let events = act(&mut app, Action::Reload(Some("echo hi".to_string())));
    assert!(matches!(events.as_slice(), [Event::Reload(_)]));
}

#[test]
fn cancel_kills_matcher_and_preview() {
    let mut app = App::default();
    // Should not panic.
    let events = act(&mut app, Action::Cancel);
    assert!(events.is_empty());
}

#[test]
fn ignore_action_is_noop() {
    let mut app = App::default();
    assert!(act(&mut app, Action::Ignore).is_empty());
}

#[test]
fn execute_silent_spawns_without_error() {
    let mut app = App::default();
    let events = act(&mut app, Action::ExecuteSilent("true".to_string()));
    assert!(events.is_empty());
}

#[test]
fn restart_matcher_action() {
    let mut app = App::default();
    let events = act(&mut app, Action::RestartMatcher);
    assert!(events.is_empty());
}

#[test]
fn delete_actions_on_empty_query_are_noops() {
    // With an empty query and cursor at 0, the delete actions find nothing to
    // remove and fall through without emitting query-changed events.
    let mut app = App::default();
    assert!(act(&mut app, Action::DeleteChar).is_empty());
    assert!(act(&mut app, Action::BackwardKillWord).is_empty());
    assert!(act(&mut app, Action::UnixLineDiscard).is_empty());
    assert!(act(&mut app, Action::UnixWordRubout).is_empty());
}

#[test]
fn delete_char_eof_deletes_when_not_empty() {
    let mut app = App::default();
    app.input.value = "abc".to_string();
    app.input.move_to_end();
    app.input.move_cursor(-1); // cursor before 'c'
    // Non-empty → DeleteCharEof removes the char under the cursor.
    let events = act(&mut app, Action::DeleteCharEof);
    assert_eq!(app.input.value, "ab");
    assert!(!app.should_quit);
    assert!(events.iter().any(|e| matches!(e, Event::RunPreview)));
}

#[test]
fn backward_delete_char_eof_deletes_when_not_empty() {
    let mut app = App::default();
    app.input.value = "abc".to_string();
    app.input.move_to_end();
    // Non-empty → BackwardDeleteCharEof removes the char before the cursor.
    let events = act(&mut app, Action::BackwardDeleteCharEof);
    assert_eq!(app.input.value, "ab");
    assert!(!app.should_quit);
    assert!(events.iter().any(|e| matches!(e, Event::RunPreview)));
}

#[test]
fn navigation_in_bottom_to_top_layout() {
    let mut app = app_with_items(&["a", "b", "c", "d", "e"]);
    // BottomToTop inverts the Down/Up scroll directions.
    app.item_list.direction = ratatui::widgets::ListDirection::BottomToTop;
    let _ = render(&mut app, 40, 6);

    act(&mut app, Action::Down(2));
    assert_eq!(app.item_list.current, 0);
    act(&mut app, Action::Up(1));
    assert_eq!(app.item_list.current, 1);
}

#[test]
fn toggle_in_out_in_bottom_to_top_layout() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.multi = true;
    // ReverseList layout drives the item list bottom-to-top.
    app.item_list.direction = ratatui::widgets::ListDirection::BottomToTop;
    app.item_list.current = 1;
    act(&mut app, Action::ToggleIn);
    act(&mut app, Action::ToggleOut);
    assert_eq!(app.item_list.selection.len(), 2);
}

#[test]
fn if_query_empty_branches() {
    let mut app = App::default();
    assert!(act(&mut app, Action::IfQueryEmpty("abort".to_string(), None)).is_empty());
    assert!(app.should_quit);

    let mut app = App::default();
    app.input.value = "x".to_string();
    assert!(
        act(
            &mut app,
            Action::IfQueryEmpty("ignore".to_string(), Some("abort".to_string())),
        )
        .is_empty()
    );
    assert!(app.should_quit);
}

#[test]
fn if_query_not_empty_branches() {
    let mut app = App::default();
    app.input.value = "x".to_string();
    assert!(act(&mut app, Action::IfQueryNotEmpty("abort".to_string(), None)).is_empty());
    assert!(app.should_quit);

    let mut app = App::default();
    assert!(
        act(
            &mut app,
            Action::IfQueryNotEmpty("ignore".to_string(), Some("abort".to_string())),
        )
        .is_empty()
    );
    assert!(app.should_quit);
}

#[test]
fn runtime_bind_and_unbind_manage_action_triggers() {
    let mut app = app_with_items(&["a", "b", "c"]);

    // `bind(act-up:suppress+last)` registers an action trigger at runtime.
    act(&mut app, Action::Bind("act-up:suppress+last".to_string()));
    assert_eq!(
        app.options.action_binds.get("up"),
        Some(&vec![Action::Suppress, Action::Last])
    );
    act(&mut app, Action::Up(1));
    assert_eq!(app.item_list.selected().unwrap().text(), "c");

    // `unbind(up)` targets the *key*, leaving the action trigger in place.
    act(&mut app, Action::Unbind("up".to_string()));
    assert!(
        app.options
            .keymap
            .get(&crate::binds::parse_key("up").unwrap())
            .is_none()
    );
    assert!(app.options.action_binds.contains_key("up"));

    // `unbind(act-up)` removes the action trigger; `up` acts normally again.
    act(&mut app, Action::Unbind("act-up".to_string()));
    assert!(!app.options.action_binds.contains_key("up"));
    act(&mut app, Action::First);
    act(&mut app, Action::Up(1));
    assert_eq!(app.item_list.selected().unwrap().text(), "b");
}

#[test]
fn conditional_invalid_chain_is_ignored() {
    // Branch chains are unvalidated at parse time; a bad action name must be
    // logged and skipped at dispatch time, not abort the event loop.
    let mut app = App::default();
    let events = act(&mut app, Action::IfQueryEmpty("not-a-real-action".to_string(), None));
    assert!(events.is_empty());
    assert!(!app.should_quit);
}

#[test]
fn conditional_subactions_are_dispatched_without_remapping() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.action_binds.insert("up".to_string(), vec![Action::Last]);

    let events = act(&mut app, Action::IfQueryEmpty("up".to_string(), None));

    assert_eq!(app.item_list.selected().unwrap().text(), "b");
    assert!(events.iter().all(|event| !matches!(event, Event::Action(_))));
}

#[test]
fn if_query_conditions_with_no_otherwise_fall_through() {
    // IfQueryEmpty with a non-empty query and no `otherwise` → empty (fall-through).
    let mut app = App::default();
    app.input.value = "x".to_string();
    assert!(act(&mut app, Action::IfQueryEmpty("abort".to_string(), None)).is_empty());

    // IfQueryNotEmpty with an empty query and no `otherwise` → empty.
    let mut app = App::default();
    assert!(act(&mut app, Action::IfQueryNotEmpty("abort".to_string(), None)).is_empty());

    // IfNonMatched with a non-empty list and no `otherwise` → empty.
    let mut app = app_with_items(&["a"]);
    assert!(act(&mut app, Action::IfNonMatched("abort".to_string(), None)).is_empty());
}

#[test]
fn next_history_at_most_recent_is_noop() {
    // history_index starts at None (most recent / current input); NextHistory
    // does nothing but still emits the query-changed events.
    let mut app = App::default();
    app.query_history = vec!["old".to_string()];
    let events = act(&mut app, Action::NextHistory);
    assert_eq!(app.input.value, "");
    assert!(events.iter().any(|e| matches!(e, Event::RunPreview)));
}

#[test]
fn execute_action_expands_and_defers_to_event_loop() {
    // `Execute` expands the command and hands it to the event loop via
    // `Event::RunExecute`, rather than spawning it here (spawning needs the
    // `Tui` to suspend skim's input reader). `{}` expands to the query since no
    // item is selected.
    let mut app = App::default();
    app.input.value = "hello".to_string();
    let events = act(&mut app, Action::Execute("echo {q}".to_string()));
    assert!(
        matches!(events.as_slice(), [Event::RunExecute(cmd, ..)] if cmd.contains("hello")),
        "expected RunExecute with expanded query, got {events:?}"
    );
}

#[test]
fn run_execute_event_runs_command_and_restarts_reader() {
    // Driving `Event::RunExecute` through `handle_event` should run the command
    // to completion, restart skim's input reader, and queue a repaint. Under
    // the test harness stderr is not a tty, so the raw-mode / alt-screen
    // toggles are skipped and only the reader-suspend + spawn path is exercised.
    use crate::tui::{Size, Tui};
    use ratatui::backend::TestBackend;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let _guard = rt.enter();

    let mut app = App::default();
    let mut tui = Tui::new_with_height_and_backend(TestBackend::new(80, 24), Size::Percent(100))
        .expect("failed to build test TUI");

    let noop = if cfg!(windows) { "rem" } else { "true" };
    rt.block_on(async {
        app.handle_event(&mut tui, &Event::RunExecute(noop.to_string(), Vec::new(), Vec::new()))
            .expect("handle_event failed");
    });

    // The reader task is (re)started after the child exits.
    assert!(tui.task.is_some(), "reader task should be running after execute");
}

#[test]
fn if_non_matched_branches() {
    let mut app = App::default();
    assert!(act(&mut app, Action::IfNonMatched("abort".to_string(), None)).is_empty());
    assert!(app.should_quit);

    let mut app = app_with_items(&["a"]);
    assert!(
        act(
            &mut app,
            Action::IfNonMatched("ignore".to_string(), Some("abort".to_string())),
        )
        .is_empty()
    );
    assert!(app.should_quit);
}

#[test]
fn history_navigation_query_mode() {
    let mut app = App::default();
    app.query_history = vec!["first".to_string(), "second".to_string()];

    // Previous goes to most recent.
    act(&mut app, Action::PreviousHistory);
    assert_eq!(app.input.value, "second");
    act(&mut app, Action::PreviousHistory);
    assert_eq!(app.input.value, "first");
    // At oldest, stays.
    act(&mut app, Action::PreviousHistory);
    assert_eq!(app.input.value, "first");

    // Next moves forward toward more recent.
    act(&mut app, Action::NextHistory);
    assert_eq!(app.input.value, "second");
    act(&mut app, Action::NextHistory);
    // Restores saved (empty) input.
    assert_eq!(app.input.value, "");
}

#[test]
fn history_navigation_empty_is_noop() {
    let mut app = App::default();
    app.input.value = "typed".to_string();
    // With no history, navigation emits nothing and leaves the query untouched.
    assert!(act(&mut app, Action::PreviousHistory).is_empty());
    assert_eq!(app.input.value, "typed");
    assert!(act(&mut app, Action::NextHistory).is_empty());
    assert_eq!(app.input.value, "typed");
}

#[test]
fn history_navigation_cmd_mode() {
    let mut app = App::default();
    app.options.interactive = true;
    app.cmd_history = vec!["ls".to_string(), "pwd".to_string()];
    act(&mut app, Action::PreviousHistory);
    assert_eq!(app.input.value, "pwd");
}

#[test]
fn paging_actions_scroll_in_default_layout() {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f", "g", "h"]);
    app.options.layout = crate::tui::options::TuiLayout::Default;
    let _ = render(&mut app, 40, 6);

    act(&mut app, Action::PageDown(1));
    act(&mut app, Action::PageUp(1));
    act(&mut app, Action::HalfPageDown(1));
    act(&mut app, Action::HalfPageUp(1));
    // Selection stays within bounds after paging.
    assert!(app.item_list.current < app.item_list.len());
}

#[test]
fn paging_actions_scroll_in_reverse_layout() {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f", "g", "h"]);
    // Reverse layout takes the mirrored scroll branches.
    app.options.layout = crate::tui::options::TuiLayout::Reverse;
    let _ = render(&mut app, 40, 6);

    act(&mut app, Action::PageDown(1));
    act(&mut app, Action::HalfPageDown(1));
    act(&mut app, Action::PageUp(1));
    act(&mut app, Action::HalfPageUp(1));
    assert!(app.item_list.current < app.item_list.len());
}

#[test]
fn deselect_all_clears_existing_selection() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.multi = true;
    // Select everything, then deselect.
    act(&mut app, Action::SelectAll);
    assert!(!app.item_list.selection.is_empty());
    let events = act(&mut app, Action::DeselectAll);
    assert!(app.item_list.selection.is_empty());
    assert!(!events.is_empty());
}

#[test]
fn custom_action_runs_callback() {
    use crate::tui::actions::ActionCallback;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let _guard = rt.enter();
    let mut app = App::default();
    let cb = ActionCallback::new_sync(|_app: &mut App| Ok(vec![Event::Action(Action::Abort)]));
    let events = rt
        .block_on(async { app.handle_action(&Action::Custom(cb), None) })
        .unwrap();
    assert!(events.iter().any(|e| matches!(e.data, Event::Action(Action::Abort))));
}

#[test]
fn custom_action_runs_async_callback() {
    use crate::tui::actions::ActionCallback;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let _guard = rt.enter();
    let mut app = App::default();
    // An async callback exercises the AsyncFnWrapper::call path.
    let cb = ActionCallback::new(|_app: &mut App| async move { Ok(vec![Event::Action(Action::Abort)]) });
    let events = rt
        .block_on(async { app.handle_action(&Action::Custom(cb), None) })
        .unwrap();
    assert!(events.iter().any(|e| matches!(e.data, Event::Action(Action::Abort))));
}

#[test]
fn bind_action_adds_action_chain() {
    let mut app = App::default();
    let key = crate::binds::parse_key("ctrl-x").unwrap();
    // Not bound by default.
    app.options.keymap.remove(&key);
    assert!(app.options.keymap.get(&key).is_none());

    act(&mut app, Action::Bind("ctrl-x:abort+up".to_string()));

    assert_eq!(app.options.keymap.get(&key), Some(&vec![Action::Abort, Action::Up(1)]));
}

#[test]
fn bind_action_binds_multiple_comma_separated_keys() {
    let mut app = App::default();
    act(&mut app, Action::Bind("ctrl-x:abort,ctrl-y:select-all".to_string()));

    let key_x = crate::binds::parse_key("ctrl-x").unwrap();
    let key_y = crate::binds::parse_key("ctrl-y").unwrap();
    assert_eq!(app.options.keymap.get(&key_x), Some(&vec![Action::Abort]));
    assert_eq!(app.options.keymap.get(&key_y), Some(&vec![Action::SelectAll]));
}

#[test]
fn bind_action_replaces_existing_binding() {
    let mut app = App::default();
    // Enter is bound to Accept(None) by default.
    let key = crate::binds::parse_key("enter").unwrap();
    assert_eq!(app.options.keymap.get(&key), Some(&vec![Action::Accept(None)]));

    act(&mut app, Action::Bind("enter:abort".to_string()));

    assert_eq!(app.options.keymap.get(&key), Some(&vec![Action::Abort]));
}

#[test]
fn unbind_action_removes_keymap_entry() {
    let mut app = App::default();
    let key = crate::binds::parse_key("enter").unwrap();
    assert!(app.options.keymap.get(&key).is_some());

    act(&mut app, Action::Unbind("enter".to_string()));

    assert!(app.options.keymap.get(&key).is_none());
}

#[test]
fn unbind_action_removes_multiple_comma_separated_keys() {
    let mut app = App::default();
    let key_up = crate::binds::parse_key("up").unwrap();
    let key_down = crate::binds::parse_key("down").unwrap();
    assert!(app.options.keymap.get(&key_up).is_some());
    assert!(app.options.keymap.get(&key_down).is_some());

    act(&mut app, Action::Unbind("up,down".to_string()));

    assert!(app.options.keymap.get(&key_up).is_none());
    assert!(app.options.keymap.get(&key_down).is_none());
}

#[test]
fn unbind_action_ignores_unparseable_keys() {
    let mut app = App::default();
    // A bogus key name is skipped without panicking; valid keys are still removed.
    let key = crate::binds::parse_key("enter").unwrap();
    act(&mut app, Action::Unbind("not-a-key,enter".to_string()));
    assert!(app.options.keymap.get(&key).is_none());
}

#[test]
fn handle_key_maps_plain_char_to_add_char() {
    let mut app = App::default();
    let events = app.handle_key(&KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    assert!(matches!(events.as_slice(), [Event::Action(Action::AddChar('a'))]));
}

#[test]
fn handle_key_shift_char_uppercases() {
    let mut app = App::default();
    let events = app.handle_key(&KeyEvent::new(KeyCode::Char('a'), KeyModifiers::SHIFT));
    assert!(matches!(events.as_slice(), [Event::Action(Action::AddChar('A'))]));
}

#[test]
fn handle_key_ctrl_c_quits() {
    let mut app = App::default();
    // The fallback Ctrl+C -> Quit branch only fires when the keymap has no
    // explicit binding for the key, so clear it first.
    let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    app.options.keymap.remove(&key);
    let events = app.handle_key(&key);
    assert!(matches!(events.as_slice(), [Event::Quit]));
}

#[test]
fn handle_key_mapped_returns_keymap_action() {
    let mut app = App::default();
    // A key bound in the default keymap returns its mapped action(s).
    let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    let events = app.handle_key(&key);
    assert!(events.iter().all(|e| matches!(e, Event::Action(_))));
    assert!(!events.is_empty());
}

#[test]
fn handle_key_matches_shifted_unicode_binding() {
    for binding in ["shift-ä", "Ä"] {
        let mut app = App::default();
        app.options.keymap = crate::binds::KeyMap::from(format!("{binding}:abort").as_str());
        let events = app.handle_key(&KeyEvent::new(KeyCode::Char('Ä'), KeyModifiers::SHIFT));
        assert!(matches!(events.as_slice(), [Event::Action(Action::Abort)]));
    }
}

#[test]
fn handle_key_unmapped_returns_empty() {
    let mut app = App::default();
    let events = app.handle_key(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::ALT));
    assert!(events.is_empty());
}

#[test]
fn handle_key_ctrl_non_c_falls_through_to_empty() {
    let mut app = App::default();
    // Ctrl + a non-'c' character that isn't in the keymap → empty.
    let key = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL);
    app.options.keymap.remove(&key);
    assert!(app.handle_key(&key).is_empty());
}

#[test]
fn handle_key_shift_non_char_falls_through_to_empty() {
    let mut app = App::default();
    // Shift + a non-character key with no binding → empty.
    let key = KeyEvent::new(KeyCode::F(5), KeyModifiers::SHIFT);
    app.options.keymap.remove(&key);
    assert!(app.handle_key(&key).is_empty());
}

#[test]
fn handle_key_ctrl_non_char_falls_through_to_empty() {
    let mut app = App::default();
    // Ctrl + a non-character key with no binding → empty.
    let key = KeyEvent::new(KeyCode::F(6), KeyModifiers::CONTROL);
    app.options.keymap.remove(&key);
    assert!(app.handle_key(&key).is_empty());
}

#[test]
fn handle_key_ignore_numlock() {
    let mut app = App::default();
    app.options.keymap.add_keymaps_str("ctrl-a:add-char(a)");
    // NUM_LOCK must not prevent the Ctrl+a binding from matching.
    let key = KeyEvent::new_with_kind_and_state(
        KeyCode::Char('a'),
        KeyModifiers::CONTROL,
        crossterm::event::KeyEventKind::Press,
        crossterm::event::KeyEventState::NUM_LOCK,
    );
    assert!(matches!(
        app.handle_key(&key).as_slice(),
        &[Event::Action(Action::AddChar('a'))]
    ));
}

#[test]
fn expand_cmd_substitutes_query() {
    let mut app = App::default();
    app.input.value = "myquery".to_string();
    let expanded = app.expand_cmd("echo {q}", false);
    assert!(expanded.contains("myquery"));
}

#[test]
fn child_env_exports_core_state_under_both_prefixes() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.input.value = "qry".to_string();
    app.item_list.select_row(0);
    app.term_area = Rect::new(0, 0, 80, 24);
    app.preview.rows = 10;
    app.preview.cols = 40;
    app.options.nth = vec!["2".to_string()];
    app.options.with_nth = vec!["1".to_string()];
    app.options.preview = Some("echo {}".to_string());
    app.layout.preview_area = Some(Rect::new(3, 20, 80, 4));

    let env = app.child_env();
    let get = |key: &str| {
        env.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };

    // Every value is exported under both prefixes.
    for (skim, fzf, value) in [
        ("SKIM_QUERY", "FZF_QUERY", "qry"),
        ("SKIM_CURRENT_ITEM", "FZF_CURRENT_ITEM", "a"),
        ("SKIM_SELECTED_ITEMS", "FZF_SELECTED_ITEMS", "a"),
        ("SKIM_SELECT_COUNT", "FZF_SELECT_COUNT", "1"),
        ("SKIM_POS", "FZF_POS", "1"),
        ("SKIM_LINES", "FZF_LINES", "24"),
        ("SKIM_COLUMNS", "FZF_COLUMNS", "80"),
        ("SKIM_DIRECTION", "FZF_DIRECTION", "up"),
        ("SKIM_INPUT_STATE", "FZF_INPUT_STATE", "enabled"),
        ("SKIM_PROMPT", "FZF_PROMPT", "> "),
        ("SKIM_POINTER", "FZF_POINTER", ">"),
        ("SKIM_PREVIEW_LINES", "FZF_PREVIEW_LINES", "10"),
        ("SKIM_PREVIEW_COLUMNS", "FZF_PREVIEW_COLUMNS", "40"),
        ("SKIM_PREVIEW_TOP", "FZF_PREVIEW_TOP", "20"),
        ("SKIM_PREVIEW_LEFT", "FZF_PREVIEW_LEFT", "3"),
        ("SKIM_NTH", "FZF_NTH", "2"),
        ("SKIM_WITH_NTH", "FZF_WITH_NTH", "1"),
    ] {
        assert_eq!(get(skim), Some(value), "{skim}");
        assert_eq!(get(fzf), Some(value), "{fzf}");
    }
}

#[test]
fn child_env_omits_variables_that_do_not_apply() {
    // No preview, no wrap, no nth, and an empty list: the matching variables
    // are absent, not empty.
    let app = App::default();
    let env = app.child_env();
    let get = |key: &str| env.iter().find(|(name, _)| name == key).map(|(_, v)| v.as_str());
    for key in [
        "SKIM_CURRENT_ITEM",
        "FZF_CURRENT_ITEM",
        "SKIM_NTH",
        "FZF_NTH",
        "SKIM_WITH_NTH",
        "FZF_WITH_NTH",
        "SKIM_WRAP",
        "FZF_WRAP",
        "SKIM_PREVIEW_LINES",
        "FZF_PREVIEW_LINES",
        "SKIM_PREVIEW_TOP",
        "FZF_PREVIEW_TOP",
    ] {
        assert_eq!(get(key), None, "{key}");
    }
    // The always-on variables are still present.
    assert_eq!(get("SKIM_POS"), Some("0"));
    assert_eq!(get("SKIM_DIRECTION"), Some("up"));
    assert_eq!(get("SKIM_INPUT_STATE"), Some("enabled"));
}

#[test]
fn child_env_wrap_and_disabled_reflect_options() {
    let mut app = app_with_items(&["a"]);
    app.options.wrap_items = true;
    app.options.disabled = true;
    app.options.layout = TuiLayout::Reverse;
    let env = app.child_env();
    let get = |key: &str| env.iter().find(|(name, _)| name == key).map(|(_, v)| v.as_str());
    assert_eq!(get("SKIM_WRAP"), Some("char"));
    assert_eq!(get("FZF_WRAP"), Some("char"));
    assert_eq!(get("SKIM_INPUT_STATE"), Some("disabled"));
    assert_eq!(get("SKIM_DIRECTION"), Some("down"));
}

#[test]
fn child_env_exports_last_action_and_key() {
    let mut app = app_with_items(&["a"]);
    let get = |app: &App, key: &str| {
        app.child_env()
            .into_iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    };

    // Present but empty before any input, like fzf.
    assert_eq!(get(&app, "SKIM_ACTION"), Some(String::new()));
    assert_eq!(get(&app, "FZF_KEY"), Some(String::new()));

    app.handle_key(&KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
    assert_eq!(get(&app, "SKIM_KEY"), Some("b".to_string()));
    assert_eq!(get(&app, "FZF_KEY"), Some("b".to_string()));

    app.handle_action(&Action::Down(1), None).unwrap();
    assert_eq!(get(&app, "SKIM_ACTION"), Some("down".to_string()));
    assert_eq!(get(&app, "FZF_ACTION"), Some("down".to_string()));

    // Synthetic events routed through the keymap must not overwrite the key.
    app.handle_key(&crate::binds::SkimEvent::Change.into());
    assert_eq!(get(&app, "SKIM_KEY"), Some("b".to_string()));
}

#[test]
fn follow_up_action_overwrites_last_action() {
    // `act-up:execute-silent(…)` dispatches `execute-silent` as a follow-up, so
    // the child must see `ACTION=execute-silent`, not `up`.
    let mut options = SkimOptions::default();
    options.bind = vec!["act-up:ignore".to_string()];
    let options = options.build();
    let mut app = App::from_options(options, Arc::new(crate::theme::ColorTheme::default()), String::new());

    app.handle_action(&Action::Up(1), None).unwrap();
    assert_eq!(app.last_action.as_deref(), Some("ignore"));
}

#[test]
fn execute_captures_env_before_a_later_action_runs() {
    // The `execute` event is handled later by the event loop, so the snapshot
    // must be taken while `execute` is still the running action.
    let mut app = app_with_items(&["a"]);
    app.input.value = "kept".to_string();
    let events = app.handle_action(&Action::Execute("true".to_string()), None).unwrap();
    act(&mut app, Action::SetQuery("later".to_string()));

    let [
        QueuedEvent {
            data: Event::RunExecute(_, env, _),
            ..
        },
    ] = events.as_slice()
    else {
        panic!("expected one RunExecute, got {events:?}");
    };
    let query = env
        .iter()
        .find(|(name, _)| name == "SKIM_QUERY")
        .map(|(_, v)| v.clone());
    let action = env
        .iter()
        .find(|(name, _)| name == "SKIM_ACTION")
        .map(|(_, v)| v.clone());
    assert_eq!(query.as_deref(), Some("kept"));
    assert_eq!(action.as_deref(), Some("execute"));
}

#[test]
fn queued_execute_actions_keep_snapshots_in_dispatch_order() {
    let mut app = app_with_items(&["a"]);
    let events = act(
        &mut app,
        Action::IfQueryEmpty("execute(true)+toggle+execute(true)".to_string(), None),
    );
    let envs: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::RunExecute(_, env, _) => Some(env),
            _ => None,
        })
        .collect();
    assert_eq!(envs.len(), 2);
    for (env, expected_count) in envs.into_iter().zip(["0", "1"]) {
        for prefix in ["SKIM", "FZF"] {
            let get = |suffix| {
                env.iter()
                    .find(|(name, _)| name == &format!("{prefix}_{suffix}"))
                    .unwrap()
                    .1
                    .as_str()
            };
            assert_eq!(get("SELECT_COUNT"), expected_count);
            assert_eq!(get("ACTION"), "execute");
        }
    }
}

#[cfg(unix)]
#[test]
fn execute_silent_exports_environment() {
    use std::time::{Duration, Instant};

    let output = tempfile::NamedTempFile::new().unwrap();
    let mut app = app_with_items(&["a"]);
    app.input.value = "kept".to_string();
    act(
        &mut app,
        Action::ExecuteSilent(format!(
            "printf '%s:%s:%s' \"$SKIM_QUERY\" \"$FZF_QUERY\" \"$SKIM_ACTION\" > {}",
            shlex::try_quote(output.path().to_str().unwrap()).unwrap(),
        )),
    );
    let started = Instant::now();
    loop {
        if std::fs::read_to_string(output.path()).unwrap() == "kept:kept:execute-silent" {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "execute-silent environment not received"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn child_env_unset_lists_omitted_names() {
    let app = app_with_items(&["a"]);
    let unset = app.child_env_unset();
    // No preview and no `--nth`: those groups are absent from the snapshot, so
    // they must be removed from the inherited environment.
    for name in [
        "SKIM_PREVIEW_LINES",
        "FZF_PREVIEW_TOP",
        "SKIM_NTH",
        "FZF_WITH_NTH",
        "SKIM_WRAP",
    ] {
        assert!(unset.iter().any(|n| n == name), "{name} should be unset");
    }
    // Exported names are not in the unset list.
    for name in ["SKIM_QUERY", "FZF_QUERY", "SKIM_CURRENT_ITEM", "FZF_KEY"] {
        assert!(!unset.iter().any(|n| n == name), "{name} should be kept");
    }
    // Every name is either exported or unset, never both and never neither.
    let exported: Vec<String> = app.child_env().into_iter().map(|(name, _)| name).collect();
    for name in App::child_env_names() {
        assert_eq!(
            exported.contains(&name),
            !unset.contains(&name),
            "{name} must be in exactly one of exported/unset"
        );
    }
}

#[test]
fn child_env_omits_oversized_selected_items() {
    let mut app = app_with_items(&["a", "b"]);
    app.item_list
        .selection
        .insert(MatchedItem::new(Arc::new("x".repeat(70 * 1024)), 0, 0));
    let env = app.child_env();
    assert!(!env.iter().any(|(name, _)| name == "SKIM_SELECTED_ITEMS"));
    assert!(app.child_env_unset().iter().any(|n| n == "FZF_SELECTED_ITEMS"));
}

#[test]
fn child_env_join_selected_items_with_newlines() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.item_list.select_row(0);
    app.item_list.select_row(2);
    let env = app.child_env();
    let selected = env
        .iter()
        .find(|(name, _)| name == "SKIM_SELECTED_ITEMS")
        .map(|(_, value)| value.as_str());
    assert_eq!(selected, Some("a\nc"));
}

#[test]
fn child_env_uses_empty_and_zero_when_nothing_selected() {
    let app = App::default();
    let env = app.child_env();
    let get = |key: &str| {
        env.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(get("SKIM_CURRENT_ITEM"), None);
    assert_eq!(get("SKIM_SELECTED_ITEMS"), Some(""));
    assert_eq!(get("SKIM_SELECT_COUNT"), Some("0"));
    assert_eq!(get("SKIM_TOTAL_COUNT"), Some("0"));
    assert_eq!(get("SKIM_MATCH_COUNT"), Some("0"));
    assert_eq!(get("SKIM_POS"), Some("0"));
}

#[test]
fn child_env_value_size_limit_counts_bytes_without_truncation() {
    for (value, exported) in [
        ("x".repeat(MAX_ENV_VALUE_BYTES), true),
        ("x".repeat(MAX_ENV_VALUE_BYTES + 1), false),
        ("é".repeat(MAX_ENV_VALUE_BYTES / 2), true),
        ("é".repeat(MAX_ENV_VALUE_BYTES / 2 + 1), false),
    ] {
        let mut app = app_with_items(&[&value]);
        app.item_list.select_row(0);
        app.input.value.clone_from(&value);
        let (env, unset) = app.child_env_snapshot(None);
        for prefix in ["SKIM", "FZF"] {
            for suffix in ["QUERY", "CURRENT_ITEM", "SELECTED_ITEMS"] {
                let name = format!("{prefix}_{suffix}");
                let actual = env.iter().find(|(key, _)| key == &name).map(|(_, v)| v);
                assert_eq!(actual, exported.then_some(&value), "{name}");
                assert_eq!(unset.contains(&name), !exported, "{name}");
            }
        }
    }
}

#[test]
fn child_env_strips_ansi_from_current_and_selected_items() {
    let mut app = app_with_items(&["\x1b[31mred\x1b[0m"]);
    app.item_list.select_row(0);
    let env = app.child_env();
    for prefix in ["SKIM", "FZF"] {
        for suffix in ["CURRENT_ITEM", "SELECTED_ITEMS"] {
            let name = format!("{prefix}_{suffix}");
            assert_eq!(env.iter().find(|(key, _)| key == &name).unwrap().1, "red");
        }
    }
}

#[test]
fn reload_actions_capture_selection_and_expand_before_clearing() {
    for action in [
        Action::Reload(Some("echo {+}".to_string())),
        Action::Reload(None),
        Action::SetCmd("echo {+}".to_string()),
    ] {
        let mut app = app_with_items(&["alpha", "beta"]);
        app.item_list.select_row(0);
        app.item_list.select_row(1);
        app.cmd = "echo default".to_string();
        let events = app.handle_action(&action, None).unwrap();
        let [
            QueuedEvent {
                data: Event::Reload(cmd),
                child_env: Some((env, _)),
                ..
            },
        ] = events.as_slice()
        else {
            panic!("expected reload with an environment, got {events:?}");
        };
        if !matches!(action, Action::Reload(None)) {
            assert!(cmd.contains("alpha") && cmd.contains("beta"), "{cmd}");
        }
        assert!(app.item_list.selection.is_empty());
        for prefix in ["SKIM", "FZF"] {
            let get = |suffix| {
                &env.iter()
                    .find(|(key, _)| key == &format!("{prefix}_{suffix}"))
                    .unwrap()
                    .1
            };
            assert_eq!(get("SELECTED_ITEMS"), "alpha\nbeta");
            assert_eq!(get("SELECT_COUNT"), "2");
            assert_eq!(get("ACTION"), action.name());
        }
    }
}

#[test]
fn queued_reloads_keep_the_query_at_dispatch() {
    let mut app = app_with_items(&["alpha"]);
    app.options.interactive = true;
    app.options.cmd = Some("echo {}".to_string());
    app.cmd = "echo {}".to_string();
    let first = app.handle_action(&Action::SetQuery("first".to_string()), None).unwrap();
    let second = app
        .handle_action(&Action::SetQuery("second".to_string()), None)
        .unwrap();
    for (events, expected) in [(second, "second"), (first, "first")] {
        let [
            QueuedEvent {
                data: Event::Reload(_),
                child_env: Some((env, _)),
                ..
            },
        ] = events.as_slice()
        else {
            panic!("expected a reload with an environment")
        };
        assert_eq!(env.iter().find(|(key, _)| key == "SKIM_QUERY").unwrap().1, expected);
    }
}

#[test]
fn child_env_omits_values_exec_cannot_carry() {
    let mut app = app_with_items(&["a\0b"]);
    app.item_list.select_row(0);
    let env = app.child_env();
    let get = |key: &str| {
        env.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    // The NUL-containing item text is skipped on both prefixes...
    assert_eq!(get("SKIM_CURRENT_ITEM"), None);
    assert_eq!(get("FZF_CURRENT_ITEM"), None);
    assert_eq!(get("SKIM_SELECTED_ITEMS"), None);
    // ...but the NUL-free variables are still exported.
    assert_eq!(get("SKIM_QUERY"), Some(""));
    assert_eq!(get("FZF_SELECT_COUNT"), Some("1"));
}

#[test]
fn calculate_preview_offset_variants() {
    let app = App::default();
    assert_eq!(app.calculate_preview_offset("+10"), 10);
    assert_eq!(app.calculate_preview_offset("+10-3"), 7);
    assert_eq!(app.calculate_preview_offset("+3+4"), 7);
    // Underflow saturates to 0.
    assert_eq!(app.calculate_preview_offset("+2-5"), 0);
}

#[test]
fn results_single_selection() {
    let mut app = app_with_items(&["a", "b", "c"]);
    let results = app.results();
    assert_eq!(results.len(), 1);
}

#[test]
fn results_multi_selection() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.multi = true;
    app.item_list.select_all();
    let results = app.results();
    assert_eq!(results.len(), 3);
}

#[test]
fn results_filter_mode_drains_items() {
    let mut app = app_with_items(&["a", "b"]);
    app.options.filter = Some("x".to_string());
    let results = app.results();
    assert_eq!(results.len(), 2);
    assert!(app.item_list.is_empty());
}

#[test]
fn resize_updates_layout() {
    let mut app = App::default();
    app.resize(120, 40);
    assert_eq!(app.layout.list_area.width, 120);
}

#[test]
fn resize_fixed_updates_layout() {
    let mut app = App::default();
    app.resize(120, 40);
    assert_eq!(app.layout.list_area.width, 120);
}

#[test]
fn restart_matcher_short_query_clears_items() {
    let mut app = app_with_items(&["a", "b"]);
    app.options.min_query_length = Some(3);
    app.input.value = "ab".to_string();
    app.restart_matcher(true);
    assert!(app.item_list.is_empty());
}

#[test]
fn handle_items_appends_to_pool() {
    let mut app = App::default();
    let items: Vec<Arc<dyn SkimItem>> = vec![Arc::new("x".to_string()), Arc::new("y".to_string())];
    app.handle_items(items);
    assert_eq!(app.item_pool.len(), 2);
}

/// Regression: a query change still in the debounce window, then new items,
/// must re-match all items. Before, the incremental run matched only the new
/// items with the new query and merged them into the old query's results.
#[test]
fn restart_matcher_after_query_change_rematches_everything() {
    let mut app = App::default();
    app.item_pool
        .append(vec![Arc::new("foo".to_string()), Arc::new("bar".to_string())]);
    app.restart_matcher(true);
    while !app.matcher_control.stopped() {
        std::thread::yield_now();
    }
    // The query changes, but the restart is debounced (not run yet).
    app.input.value = "bar".to_string();
    app.item_pool.append(vec![Arc::new("baz".to_string())]);
    let generation = app.item_list.matcher_generation.load(Ordering::Acquire);
    app.restart_matcher(false);
    // A full re-match starts a new generation (Replace) over every item.
    assert_eq!(app.item_list.matcher_generation.load(Ordering::Acquire), generation + 1);
    while !app.matcher_control.stopped() {
        std::thread::yield_now();
    }
    let processed = app.item_list.take_processed().unwrap();
    app.item_list.apply_processed(processed);
    assert_eq!(app.item_list.len(), 1);
    assert_eq!(app.item_list.get(0).unwrap().text(), "bar");
}

/// The empty query publishes a view of the pool, not one `MatchedItem` per item.
#[test]
fn empty_query_matcher_publishes_pool_view() {
    let mut app = App::default();
    app.matcher = crate::matcher::Matcher::from_options(&app.options);
    app.item_pool
        .append(vec![Arc::new("foo".to_string()), Arc::new("bar".to_string())]);
    let run = |app: &mut App, query: &str| {
        app.input.value = query.to_string();
        app.restart_matcher(true);
        while !app.matcher_control.stopped() {
            std::thread::yield_now();
        }
        app.item_list.processed_items.lock().unwrap().take().unwrap()
    };
    let processed = run(&mut app, "");
    assert_eq!(processed.items.len(), 0);
    assert_eq!(processed.all.as_ref().map(|all| all.len), Some(2));
    assert_eq!(app.matcher_control.get_num_matched(), 2);

    let processed = run(&mut app, "bar");
    assert!(processed.all.is_none());
    assert_eq!(processed.items.len(), 1);
}

#[test]
fn restart_matcher_no_sort_uses_append_strategy() {
    // A non-force restart with no_sort takes the Append merge-strategy branch.
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.no_sort = true;
    app.restart_matcher(false);
    // Restarting the matcher must not panic and leaves a live matcher control.
    assert!(!app.should_quit);
}

// ---------------------------------------------------------------------------
// Rendering — the `Widget for &mut App` path, driven with a ratatui Buffer.
// ---------------------------------------------------------------------------

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

fn render(app: &mut App, width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    app.render(area, &mut buf);
    buf
}

#[test]
fn render_default_app_populates_buffer() {
    let mut app = app_with_items(&["alpha", "beta", "gamma"]);
    let buf = render(&mut app, 80, 24);
    // The first item should appear somewhere in the rendered buffer.
    let rendered = buffer_to_string(&buf);
    assert!(rendered.contains("alpha"));
    // Cursor position is updated during render.
    assert!(app.cursor_pos.0 <= 80);
}

#[cfg(feature = "cli")]
#[test]
fn render_no_color_resets_colors_before_later_overrides() {
    use ratatui::style::Color;

    for (flags, expected) in [
        (["--color=prompt:42", "--no-color"], Color::Reset),
        (["--no-color", "--color=prompt:42"], Color::Indexed(42)),
    ] {
        let args = flags.map(String::from);
        let options = SkimOptions::merge_args_and_parse("sk".into(), None, None, args, None)
            .unwrap()
            .build();
        let theme = Arc::new(crate::theme::ColorTheme::init_from_options(&options));
        let mut app = App::from_options(options, theme, String::new());
        let buf = render(&mut app, 20, 5);
        let prompt = &buf[(0, 4)];
        assert_eq!(prompt.symbol(), ">");
        assert_eq!(prompt.fg, expected, "{flags:?}");
    }
}

#[test]
fn render_with_margins_larger_than_the_screen() {
    let options = crate::options::SkimOptionsBuilder::default()
        .margin("100%")
        .header("header")
        .border(crate::tui::BorderType::Rounded)
        .preview("echo preview")
        .build()
        .unwrap();
    let mut app = App::from_options(options, Arc::new(crate::theme::ColorTheme::default()), String::new());
    let _ = render(&mut app, 80, 24);
    assert_eq!(app.layout.list_area.height, 0);
}

#[test]
fn render_with_preview_and_border() {
    let mut app = app_with_items(&["one", "two"]);
    app.options.preview = Some("echo hi".to_string());
    app.options.border = crate::tui::BorderType::Rounded;
    // Rebuild layout so the preview/border areas are accounted for.
    app.layout_template = LayoutTemplate::from_options(&app.options, app.header.height());
    let _ = render(&mut app, 80, 24);
    assert!(app.pending_preview_run || app.layout.preview_area.is_some());
}

#[test]
fn render_hidden_info_sets_no_status() {
    let mut app = app_with_items(&["x"]);
    app.options.info.display = InfoDisplay::Hidden;
    let _ = render(&mut app, 40, 10);
    assert!(app.input.status_info.is_none());
}

#[test]
fn render_regex_mode_reports_re_indicator() {
    let mut app = app_with_items(&["x"]);
    app.options.regex = true;
    let _ = render(&mut app, 40, 10);
    let info = app.input.status_info.as_ref().expect("status info present");
    assert_eq!(info.matcher_mode, "RE");
}

fn buffer_to_string(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------
// Mouse / scroll helpers.
// ---------------------------------------------------------------------------

#[test]
fn update_spinner_toggles_when_reading() {
    let mut app = App::default();
    // Pool reports un-taken items -> spinner should turn on.
    app.handle_items(vec![Arc::new("a".to_string())]);
    assert!(!app.show_spinner);
    app.update_spinner();
    assert!(app.show_spinner);
}

#[test]
fn toggle_spinner_flips_flag() {
    let mut app = App::default();
    let before = app.show_spinner;
    app.toggle_spinner();
    assert_ne!(app.show_spinner, before);
}

#[test]
fn update_spinner_hides_after_grace_period() {
    use std::time::Duration;
    let mut app = App::default();
    // Spinner is on but nothing is being read (pool drained).
    app.show_spinner = true;
    // Force the grace period to have elapsed so the spinner can turn off.
    app.spinner_last_change = past_instant(Duration::from_secs(10));
    app.update_spinner();
    assert!(!app.show_spinner);
}

#[test]
fn run_preview_callback_multi_selection() {
    use crate::tui::PreviewCallback;
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.preview = None;
    app.options.multi = true;
    app.options.preview_fn = Some(PreviewCallback::from(|items: Vec<Arc<dyn SkimItem>>| {
        vec![format!("{} selected", items.len())]
    }));
    // Select two items so the multi branch collects from the selection set.
    act(&mut app, Action::Select);
    act(&mut app, Action::Down(1));
    act(&mut app, Action::Select);
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    app.run_preview(&mut tui).unwrap();
    app.preview.thread_handle.take().unwrap().join().unwrap();
    let content = app.preview.content.read().unwrap();
    let crate::tui::preview::PreviewContent::Text(text) = &*content else {
        panic!("expected text preview");
    };
    assert_eq!(
        text.lines[0].to_string(),
        format!("{} selected", app.item_list.selection.len())
    );
}

#[test]
fn streaming_preview_receives_cursor_item_independent_of_selection() {
    use crate::tui::PreviewCallback;
    use std::sync::mpsc;

    for (multi, items) in [(false, vec!["a", "b"]), (true, vec!["a", "b"]), (true, vec![])] {
        let mut app = app_with_items(&items);
        app.options.preview = None;
        app.options.multi = multi;
        if !items.is_empty() {
            app.item_list.select_row(0);
            app.item_list.current = 1;
        }
        let (tx, rx) = mpsc::channel();
        app.options.preview_fn = Some(PreviewCallback::streaming(move |current, selected, _writer| {
            tx.send((
                selected.iter().map(|item| item.text().into_owned()).collect::<Vec<_>>(),
                current.map(|item| item.text().into_owned()),
            ))
            .unwrap();
            Ok(())
        }));
        app.last_preview_spawn = past_instant(Duration::from_secs(1));
        let mut tui = test_tui();
        app.run_preview(&mut tui).unwrap();
        let (selected, current) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if items.is_empty() {
            assert_eq!(selected, [] as [String; 0]);
            assert!(current.is_none());
        } else {
            assert_eq!(selected, vec![if multi { "a" } else { "b" }]);
            assert_eq!(current.as_deref(), Some("b"));
        }
        app.preview.thread_handle.take().unwrap().join().unwrap();
    }
}

#[test]
fn run_preview_callback_with_no_items() {
    use crate::tui::PreviewCallback;
    let mut app = App::default(); // empty item list
    app.options.preview = None;
    app.options.preview_fn = Some(PreviewCallback::from(|items: Vec<Arc<dyn SkimItem>>| {
        vec![format!("count={}", items.len())]
    }));
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    // No selection and nothing selected → empty selection vector branch.
    app.run_preview(&mut tui).unwrap();
    app.preview.thread_handle.take().unwrap().join().unwrap();
    let content = app.preview.content.read().unwrap();
    let crate::tui::preview::PreviewContent::Text(text) = &*content else {
        panic!("expected text preview");
    };
    assert_eq!(text.lines[0].to_string(), "count=0");
}

#[test]
fn scroll_moves_current_based_on_position() {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f", "g", "h"]);
    // Establish a concrete layout first.
    let _ = render(&mut app, 80, 6);
    let inner = app.list_inner_area();

    // Clicking the top row maps to the first item.
    app.scroll(ratatui::layout::Position { x: inner.x, y: inner.y });
    assert_eq!(app.item_list.current, 0);

    // Clicking lower in the track maps to a strictly later item.
    let bottom = ratatui::layout::Position {
        x: inner.x,
        y: inner.y + inner.height.saturating_sub(1),
    };
    app.scroll(bottom);
    assert!(app.item_list.current > 0);
    assert!(app.item_list.current < app.item_list.len());
}

#[test]
fn scrollbar_column_none_when_items_fit() {
    let mut app = app_with_items(&["a", "b"]);
    let _ = render(&mut app, 80, 24);
    // Few items in a tall list -> no scrollbar.
    assert!(app.scrollbar_column().is_none());
}

// ---------------------------------------------------------------------------
// handle_event dispatch (requires a backend-backed Tui for the event channel).
// ---------------------------------------------------------------------------

use crate::tui::Size;
use crate::tui::backend::Tui;
use ratatui::backend::TestBackend;

fn test_tui() -> Tui<TestBackend> {
    Tui::new_with_height_and_backend(TestBackend::new(40, 10), Size::Percent(100)).expect("failed to build test TUI")
}

/// Drain every event currently queued on the TUI's channel.
fn drain_events(tui: &mut Tui<TestBackend>) -> Vec<Event> {
    let mut out = Vec::new();
    while let Ok(ev) = tui.try_next() {
        out.push(ev.data);
    }
    out
}

#[test]
fn handle_key_only_queues_zero_or_one_for_the_current_count() {
    let mut app = App::default();
    let mut tui = test_tui();
    app.options.no_sort = true;
    app.matcher = Matcher::from_options(&app.options);
    act(&mut app, Action::Bind("zero:accept,one:accept".to_string()));
    app.item_pool.append(vec![Arc::new("a".to_string())]);
    app.restart_matcher(false);
    app.reader_done = true;
    app.poll_completion_events();

    app.handle_event(&mut tui, &Event::Key(SkimEvent::Zero.into())).unwrap();
    assert!(drain_events(&mut tui).is_empty());
    app.handle_event(&mut tui, &Event::Key(SkimEvent::One.into())).unwrap();
    assert!(matches!(
        drain_events(&mut tui).as_slice(),
        [Event::Action(Action::Accept(_))]
    ));

    app.restart_matcher_debounced();
    app.handle_event(&mut tui, &Event::Key(SkimEvent::One.into())).unwrap();
    assert!(drain_events(&mut tui).is_empty());
}

#[test]
fn queued_key_actions_keep_their_trigger_for_commands() {
    for (bind, expected) in [
        ("a:execute(true)", &["a"][..]),
        ("change:execute(true)", &["a", "b"][..]),
    ] {
        let mut app = App::default();
        let mut tui = test_tui();
        act(&mut app, Action::Bind(bind.to_string()));
        for c in ['a', 'b'] {
            tui.queue_event(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)))
                .unwrap();
        }
        let mut triggers = Vec::new();
        while let Ok(event) = tui.try_next() {
            if let Event::RunExecute(_, env, _) = event.data {
                let key = |name| env.iter().find(|(k, _)| k == name).unwrap().1.clone();
                assert_eq!(key("SKIM_KEY"), key("FZF_KEY"));
                triggers.push(key("SKIM_KEY"));
            } else {
                app.handle_queued_event(&mut tui, event).unwrap();
            }
        }
        assert_eq!(app.last_key.as_deref(), Some("b"));
        assert_eq!(triggers, expected);
    }
}

#[test]
fn result_guard_rejects_a_newer_result_with_the_same_count() {
    let mut app = App::default();
    app.options.no_sort = true;
    app.matcher = Matcher::from_options(&app.options);
    app.item_pool.append(vec![Arc::new("a".to_string())]);
    app.restart_matcher(false);
    app.reader_done = true;
    let old =
        QueuedEvent::from(Event::Key(SkimEvent::One.into())).guarded_by(EventGuard::CurrentResult(app.result_revision));
    assert!(app.ready_event(old.clone()).is_some());

    app.restart_matcher(true);
    app.poll_completion_events();
    assert_eq!(app.current_zero_or_one_event(), Some(SkimEvent::One));
    assert!(app.ready_event(old).is_none());
}

#[test]
fn completion_waits_for_actions_from_a_key_queued_after_result() {
    let mut app = App::default();
    let mut tui = test_tui();
    app.options.no_sort = true;
    app.matcher = Matcher::from_options(&app.options);
    act(&mut app, Action::Bind("one:accept".to_string()));
    app.item_pool.append(vec![Arc::new("a".to_string())]);
    app.restart_matcher(false);
    app.reader_done = true;
    app.handle_event(&mut tui, &Event::Heartbeat).unwrap();
    tui.queue_event(Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)))
        .unwrap();
    while let Ok(event) = tui.try_next() {
        app.handle_queued_event(&mut tui, event).unwrap();
    }
    assert_eq!(app.input.value, "x");
    assert!(!app.should_quit);
}

#[test]
fn pending_completion_does_not_send_into_a_full_event_queue() {
    let mut app = App::default();
    let mut tui = test_tui();
    (tui.event_tx, tui.event_rx) = tokio::sync::mpsc::channel(1);
    app.reader_done = true;
    app.result_pending = true;
    app.poll_completion_events();
    tui.queue_event(Event::PreviewReady).unwrap();

    app.dispatch_idle_completion(&mut tui).unwrap();
    assert!(app.zero_or_one_pending.is_some());
    let event = tui.try_next().unwrap();
    app.handle_queued_event(&mut tui, event).unwrap();
    assert!(app.zero_or_one_pending.is_none());
    assert!(tui.try_next().is_err());
}

#[test]
fn completion_bindings_respect_queued_input_and_new_result_batches() {
    for (queued, bind, expected_query, accept) in [
        (vec![], "one:accept+abort", "", true),
        (vec![], "result:reload(echo b),one:accept", "", false),
        (
            vec![Event::Key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE))],
            "one:accept",
            "x",
            false,
        ),
        (
            vec![
                Event::AppendItems(vec![Arc::new("b".to_string()), Arc::new("c".to_string())]),
                Event::Heartbeat,
            ],
            "one:accept",
            "",
            false,
        ),
        (
            vec![Event::Action(Action::Unbind("load,result,one".to_string()))],
            "load:set-query(unexpected),result:set-query(unexpected),one:accept",
            "",
            false,
        ),
    ] {
        let mut app = App::default();
        let mut tui = test_tui();
        app.options.no_sort = true;
        app.matcher = Matcher::from_options(&app.options);
        act(&mut app, Action::Bind(bind.to_string()));
        app.item_pool.append(vec![Arc::new("a".to_string())]);
        app.restart_matcher(false);
        app.reader_done = true;

        for event in queued {
            tui.queue_event(event).unwrap();
        }
        app.handle_event(&mut tui, &Event::Heartbeat).unwrap();
        let mut saw_reload = false;
        while let Ok(event) = tui.try_next() {
            if matches!(event.data, Event::Reload(_)) {
                // Only Skim owns the reader. Check that the request alone invalidates `one`.
                saw_reload = true;
            } else {
                app.handle_queued_event(&mut tui, event).unwrap();
            }
        }
        assert_eq!(saw_reload, bind.contains(":reload("));
        assert_eq!(app.input.value, expected_query);
        assert_eq!(app.should_quit, accept);
        assert_eq!(app.final_action, accept.then_some(Action::Accept(None)));
    }
}

#[test]
fn heartbeat_starts_matching_items_added_during_a_finished_batch() {
    let mut app = App::default();
    let mut tui = test_tui();
    app.options.no_sort = true;
    app.matcher = Matcher::from_options(&app.options);
    app.item_pool.append(vec![Arc::new("a".to_string())]);
    app.restart_matcher(false);
    app.reader_done = true;
    app.item_pool.append(vec![Arc::new("b".to_string())]);

    app.handle_event(&mut tui, &Event::Heartbeat).unwrap();

    assert_eq!(app.item_pool.num_not_taken(), 0);
    assert_eq!(app.matcher_control.total_matches(), 2);
    assert!(app.result_pending);
}

#[test]
fn handle_event_paste_strips_newlines_into_query() {
    let mut app = App::default();
    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::Paste("foo\nbar\r".to_string()))
        .unwrap();
    // Newlines/CRs are stripped; the rest is inserted into the query.
    assert_eq!(app.input.value, "foobar");
}

#[test]
fn handle_event_paste_only_newlines_is_noop() {
    let mut app = App::default();
    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::Paste("\n\r".to_string())).unwrap();
    assert_eq!(app.input.value, "");
}

#[test]
fn handle_event_clear_items_empties_pool() {
    let mut app = App::default();
    app.handle_items(vec![Arc::new("a".to_string()), Arc::new("b".to_string())]);
    assert!(!app.item_pool.is_empty());

    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::ClearItems).unwrap();
    assert_eq!(app.item_pool.len(), 0);
}

#[test]
fn handle_event_append_items_grows_pool() {
    let mut app = App::default();
    let mut tui = test_tui();
    let items: Vec<Arc<dyn SkimItem>> = vec![Arc::new("x".to_string())];
    app.handle_event(&mut tui, &Event::AppendItems(items)).unwrap();
    assert_eq!(app.item_pool.len(), 1);
}

#[test]
fn handle_event_action_emits_render() {
    let mut app = App::default();
    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::Action(Action::AddChar('z')))
        .unwrap();
    assert_eq!(app.input.value, "z");
    // An Action always queues a follow-up Render event.
    assert!(drain_events(&mut tui).iter().any(|e| matches!(e, Event::Render)));
}

#[test]
fn handle_event_key_maps_to_action_events() {
    let mut app = App::default();
    let mut tui = test_tui();
    let key = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::empty());
    app.handle_event(&mut tui, &Event::Key(key)).unwrap();
    // The plain character is dispatched as an AddChar action event.
    assert!(
        drain_events(&mut tui)
            .iter()
            .any(|e| matches!(e, Event::Action(Action::AddChar('q'))))
    );
}

#[test]
fn handle_event_render_draws_without_error() {
    let mut app = app_with_items(&["alpha", "beta"]);
    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::Render).unwrap();
    let rendered = buffer_to_string(tui.backend().buffer());
    assert!(rendered.contains("alpha"), "got {rendered:?}");
    assert!(rendered.contains("beta"), "got {rendered:?}");
}

#[test]
fn handle_event_error_bails_and_exits() {
    let mut app = App::default();
    let mut tui = test_tui();
    let result = app.handle_event(&mut tui, &Event::Error("boom".to_string()));
    assert!(result.is_err());
}

#[test]
fn handle_event_invalid_input_is_noop() {
    let mut app = App::default();
    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::InvalidInput).unwrap();
    assert_eq!(app.input.value, "");
    assert!(!app.should_quit);
    assert!(drain_events(&mut tui).is_empty());
}

#[test]
fn handle_event_heartbeat_updates_spinner_and_renders() {
    let mut app = App::default();
    // Pending items make the spinner want to show; force a render to be due.
    app.handle_items(vec![Arc::new("a".to_string())]);
    app.needs_render.store(true, Ordering::Relaxed);
    app.last_render_timer = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();

    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::Heartbeat).unwrap();
    // A render is queued once the frame-rate gate has elapsed.
    assert!(drain_events(&mut tui).iter().any(|e| matches!(e, Event::Render)));
}

#[test]
fn handle_event_run_preview_is_ok() {
    let mut app = app_with_items(&["a"]);
    let mut tui = test_tui();
    // No preview configured → run_preview is a no-op but must not error.
    app.handle_event(&mut tui, &Event::RunPreview).unwrap();
    assert!(app.preview.thread_handle.is_none());
    assert!(!app.preview.is_loading());
    assert!(drain_events(&mut tui).is_empty());
}

#[test]
fn handle_event_preview_ready_marks_ready() {
    use crate::tui::PreviewCallback;
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let rx = Arc::new(std::sync::Mutex::new(rx));
    let mut app = App::default();
    app.options.preview_window.offset = Some("+2".to_string());
    app.options.preview_fn = Some(PreviewCallback::from(move |_| {
        let _ = rx.lock().unwrap().recv();
        Vec::new()
    }));
    app.last_preview_spawn = past_instant(Duration::from_secs(1));
    let mut tui = test_tui();
    app.run_preview(&mut tui).unwrap();
    assert!(app.preview.is_loading());

    app.needs_render.store(false, Ordering::Relaxed);
    app.handle_event(&mut tui, &Event::PreviewReady).unwrap();
    assert!(!app.preview.is_loading());
    assert_eq!(app.preview.scroll_y, 1);
    assert!(app.needs_render.load(Ordering::Relaxed));

    tx.send(()).unwrap();
    app.preview.thread_handle.take().unwrap().join().unwrap();
}

#[test]
fn handle_event_clear_clears_backend() {
    let mut app = app_with_items(&["a"]);
    let mut tui = test_tui();
    app.handle_event(&mut tui, &Event::Render).unwrap();
    assert!(buffer_to_string(tui.backend().buffer()).contains('a'));
    app.handle_event(&mut tui, &Event::Clear).unwrap();
    assert!(!buffer_to_string(tui.backend().buffer()).contains('a'));
    app.handle_event(&mut tui, &Event::Redraw).unwrap();
    assert!(buffer_to_string(tui.backend().buffer()).contains('a'));
}

#[test]
fn handle_event_resize_reflows_and_reruns_preview() {
    let mut app = app_with_items(&["a", "b"]);
    let _ = render(&mut app, 40, 10);
    let mut tui = test_tui();
    // The backend reports the new size before sending the resize event.
    tui.backend_mut().resize(60, 20);
    app.handle_event(&mut tui, &Event::Resize(60, 20)).unwrap();
    assert_eq!(app.layout.list_area.width, 60);
}

// ---------------------------------------------------------------------------
// Mouse handling via handle_event(Event::Mouse(..)).
// ---------------------------------------------------------------------------

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

fn mouse(kind: MouseEventKind, col: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column: col,
        row,
        modifiers: KeyModifiers::empty(),
    }
}

#[test]
fn mouse_scroll_up_and_down_move_selection() {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f"]);
    let _ = render(&mut app, 40, 6);
    let mut tui = test_tui();

    // Each wheel step asks for a render: the wheel does not go through `Event::Action`.
    for (kind, expected) in [(MouseEventKind::ScrollUp, 1), (MouseEventKind::ScrollDown, 0)] {
        app.needs_render.store(false, Ordering::Relaxed);
        app.handle_event(&mut tui, &Event::Mouse(mouse(kind, 1, 1))).unwrap();
        assert!(app.needs_render.load(Ordering::Relaxed));
        assert_eq!(app.item_list.current, expected, "{kind:?}");
    }
}

#[test]
fn mouse_left_click_selects_item_row() {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f"]);
    let _ = render(&mut app, 40, 6);
    let inner = app.list_inner_area();
    let mut tui = test_tui();

    // Click a row inside the list area.
    let click = mouse(MouseEventKind::Down(MouseButton::Left), inner.x, inner.y);
    app.handle_event(&mut tui, &Event::Mouse(click)).unwrap();
    assert_ne!(app.item_list.current, 0);
    assert!(!app.currently_scrolling);
    assert!(
        drain_events(&mut tui)
            .iter()
            .any(|event| matches!(event, Event::RunPreview))
    );
}

#[test]
fn mouse_drag_and_release_toggle_scrolling() {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
    let _ = render(&mut app, 40, 4);
    let mut tui = test_tui();

    // Force a scrubbing session, then drag and release.
    app.currently_scrolling = true;
    let inner = app.list_inner_area();
    app.handle_event(
        &mut tui,
        &Event::Mouse(mouse(MouseEventKind::Drag(MouseButton::Left), inner.x, inner.y + 1)),
    )
    .unwrap();
    assert!(app.currently_scrolling);

    app.handle_event(
        &mut tui,
        &Event::Mouse(mouse(MouseEventKind::Up(MouseButton::Left), inner.x, inner.y)),
    )
    .unwrap();
    assert!(!app.currently_scrolling);
}

#[test]
fn mouse_scroll_over_preview_area_scrolls_preview() {
    let mut app = app_with_items(&["a", "b"]);
    app.options.preview = Some("echo hi".to_string());
    app.layout_template = LayoutTemplate::from_options(&app.options, app.header.height());
    let _ = render(&mut app, 80, 24);
    let mut tui = test_tui();

    let preview_area = app.layout.preview_area.expect("preview area should exist");
    let pos_col = preview_area.x + preview_area.width / 2;
    let pos_row = preview_area.y + preview_area.height / 2;
    // Scrolling over the preview area routes to the preview, not the list.
    app.handle_event(
        &mut tui,
        &Event::Mouse(mouse(MouseEventKind::ScrollUp, pos_col, pos_row)),
    )
    .unwrap();
    app.handle_event(
        &mut tui,
        &Event::Mouse(mouse(MouseEventKind::ScrollDown, pos_col, pos_row)),
    )
    .unwrap();
    // The scroll-down advanced the preview viewport.
    assert!(app.preview.scroll_y > 0);
    assert_eq!(app.item_list.current, 0);
}

/// A left mouse-button press at the given cell.
fn mouse_down(col: u16, row: u16) -> MouseEvent {
    mouse(MouseEventKind::Down(MouseButton::Left), col, row)
}

#[test]
fn mouse_selection_change_requests_preview() -> Result<()> {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f"]);
    let _ = render(&mut app, 40, 6);
    let inner = app.list_inner_area();

    // The default layout is bottom-to-top, so the current item (0) sits on the
    // bottom row; item 1 occupies the row just above it.
    let item_one_row = inner.y + inner.height - 2;
    // Clicking a different row moves the cursor and asks for a fresh preview.
    let events = app.handle_mouse(mouse_down(inner.x, item_one_row))?;

    assert_eq!(app.item_list.current, 1);
    assert!(events.iter().any(|event| matches!(event.data, Event::RunPreview)));
    assert!(app.needs_render.load(Ordering::Relaxed));
    Ok(())
}

#[test]
fn double_click_keeps_first_click_and_emits_binding_event() -> Result<()> {
    let mut app = app_with_items(&["a", "b", "c"]);
    let _ = render(&mut app, 40, 6);
    let inner = app.list_inner_area();
    let item_one_row = inner.y + inner.height - 2;

    let first = app.handle_mouse(mouse_down(inner.x, item_one_row))?;
    assert_eq!(app.item_list.current, 1);
    assert!(first.iter().any(|event| matches!(event.data, Event::RunPreview)));
    assert!(
        !first
            .iter()
            .any(|event| matches!(&event.data, Event::Key(key) if *key == SkimEvent::DoubleClick.key_event()))
    );

    let second = app.handle_mouse(mouse_down(inner.x, item_one_row))?;
    assert!(
        second
            .iter()
            .any(|event| matches!(&event.data, Event::Key(key) if *key == SkimEvent::DoubleClick.key_event()))
    );

    app.last_left_click = past_instant(std::time::Duration::from_millis(501));
    let late = app.handle_mouse(mouse_down(inner.x, item_one_row))?;
    assert!(
        !late
            .iter()
            .any(|event| matches!(&event.data, Event::Key(key) if *key == SkimEvent::DoubleClick.key_event()))
    );
    Ok(())
}

#[test]
fn mouse_selection_same_item_only_requests_render() -> Result<()> {
    let mut app = app_with_items(&["a", "b", "c", "d", "e", "f"]);
    let _ = render(&mut app, 40, 6);
    let inner = app.list_inner_area();

    // Bottom-to-top layout: the current item (0) renders on the bottom row.
    let current_row = inner.y + inner.height - 1;
    // Clicking the already-current row only redraws; no preview is requested.
    let events = app.handle_mouse(mouse_down(inner.x, current_row))?;

    assert_eq!(app.item_list.current, 0);
    assert!(!events.iter().any(|event| matches!(event.data, Event::RunPreview)));
    assert!(app.needs_render.load(Ordering::Relaxed));
    Ok(())
}

#[test]
fn mouse_other_event_is_ignored() {
    let mut app = app_with_items(&["a"]);
    let _ = render(&mut app, 40, 6);
    let mut tui = test_tui();
    // Moving the mouse (no button) falls through to the ignore arm.
    app.handle_event(&mut tui, &Event::Mouse(mouse(MouseEventKind::Moved, 1, 1)))
        .unwrap();
    assert_eq!(app.item_list.current, 0);
    assert!(drain_events(&mut tui).is_empty());
}

/// Build a bordered list whose items overflow the visible rows, so the
/// scrollbar is rendered and `scrollbar_column` returns `Some`.
fn overflowing_bordered_app() -> App {
    let items: Vec<String> = (0..30).map(|i| format!("item{i}")).collect();
    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
    let mut app = app_with_items(&refs);
    app.options.border = crate::tui::BorderType::Rounded;
    // A non-empty thumb makes the scrollbar render when items overflow.
    app.item_list.scrollbar_thumb = "│".to_string();
    app.layout_template = LayoutTemplate::from_options(&app.options, app.header.height());
    let _ = render(&mut app, 20, 8);
    app
}

#[test]
fn bordered_list_inner_area_is_inset() {
    let app = overflowing_bordered_app();
    let full = app.layout.list_area;
    let inner = app.list_inner_area();
    // The border insets the inner area by one cell on each side.
    assert_eq!(inner.width, full.width.saturating_sub(2));
    assert_eq!(inner.height, full.height.saturating_sub(2));
}

#[test]
fn scrollbar_column_some_when_items_overflow() {
    let app = overflowing_bordered_app();
    // With a thumb set and items overflowing, the scrollbar column is reported.
    let (inner, col) = app.scrollbar_column().expect("scrollbar should be present");
    assert_eq!(col, inner.x + inner.width - 1);
}

#[test]
fn mouse_click_on_scrollbar_starts_scrubbing() {
    let mut app = overflowing_bordered_app();
    let mut tui = test_tui();
    let (inner, col) = app.scrollbar_column().expect("scrollbar should be present");
    // Click exactly on the scrollbar column inside the list → scrub session.
    let click = mouse(MouseEventKind::Down(MouseButton::Left), col, inner.y + 1);
    app.handle_event(&mut tui, &Event::Mouse(click)).unwrap();
    assert!(app.currently_scrolling);
}

#[test]
fn mouse_click_in_list_body_moves_cursor() {
    let mut app = overflowing_bordered_app();
    let mut tui = test_tui();
    let inner = app.list_inner_area();
    // Click in the body (not the scrollbar column) selects that visual row.
    let click = mouse(MouseEventKind::Down(MouseButton::Left), inner.x, inner.y + 2);
    app.handle_event(&mut tui, &Event::Mouse(click)).unwrap();
    assert!(!app.currently_scrolling);
}

#[test]
fn mouse_drag_on_scrollbar_scrolls_list() {
    let mut app = overflowing_bordered_app();
    let mut tui = test_tui();
    let (inner, col) = app.scrollbar_column().expect("scrollbar should be present");
    // Begin a scrub, then drag lower down the track to move the selection.
    let click = mouse(MouseEventKind::Down(MouseButton::Left), col, inner.y);
    app.handle_event(&mut tui, &Event::Mouse(click)).unwrap();
    let drag = mouse(
        MouseEventKind::Drag(MouseButton::Left),
        col,
        inner.y + inner.height.saturating_sub(1),
    );
    app.handle_event(&mut tui, &Event::Mouse(drag)).unwrap();
    assert!(app.item_list.current > 0);
}

// ---------------------------------------------------------------------------
// Multi-select toggles.
// ---------------------------------------------------------------------------

#[test]
fn toggle_in_selects_and_steps() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.multi = true;
    act(&mut app, Action::ToggleIn);
    assert_eq!(app.item_list.selection.len(), 1);
}

#[test]
fn toggle_out_selects_and_steps() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.multi = true;
    act(&mut app, Action::ToggleOut);
    assert_eq!(app.item_list.selection.len(), 1);
}

#[test]
fn toggle_all_flips_every_item() {
    let mut app = app_with_items(&["a", "b", "c"]);
    app.options.multi = true;
    // From an empty selection, ToggleAll selects all three.
    act(&mut app, Action::ToggleAll);
    assert_eq!(app.item_list.selection.len(), 3);
    // A second ToggleAll clears them again.
    act(&mut app, Action::ToggleAll);
    assert!(app.item_list.selection.is_empty());
}

// ---------------------------------------------------------------------------
// run_preview branches (text preview, callback preview, debounce).
// ---------------------------------------------------------------------------

use std::time::{Duration, Instant};

/// A [`SkimItem`] whose preview is inline text, hitting the `ItemPreview::Text` arm.
#[derive(Debug)]
struct TextPreviewItem;

impl SkimItem for TextPreviewItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed("item")
    }
    fn preview(&self, _ctx: PreviewContext) -> ItemPreview {
        ItemPreview::Text("hello preview".to_string())
    }
}

fn app_with_one(item: Arc<dyn SkimItem>) -> App {
    let mut app = App::default();
    app.item_pool.append(vec![item]);
    app.item_list.append(&app.item_pool, &mut vec![MatchEntry::default()]);
    app.item_list.height = 10;
    app
}

#[test]
fn run_preview_renders_inline_text() {
    let mut app = app_with_one(Arc::new(TextPreviewItem));
    app.options.preview = Some("ignored".to_string());
    // Defeat the debounce window.
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    app.run_preview(&mut tui).unwrap();
    // The inline text is loaded as preview content (3 chars across one line).
    assert!(app.preview.total_lines >= 1);
    // A ready preview queues a PreviewReady event.
    assert!(drain_events(&mut tui).iter().any(|e| matches!(e, Event::PreviewReady)));
}

#[test]
fn run_preview_uses_preview_callback() {
    use crate::tui::PreviewCallback;
    let mut app = app_with_items(&["a", "b"]);
    app.options.preview = None;
    app.options.preview_fn = Some(PreviewCallback::from(|_items: Vec<Arc<dyn SkimItem>>| {
        vec!["callback line".to_string()]
    }));
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    app.run_preview(&mut tui).unwrap();
    app.preview.thread_handle.take().unwrap().join().unwrap();
    let content = app.preview.content.read().unwrap();
    let crate::tui::preview::PreviewContent::Text(text) = &*content else {
        panic!("expected text preview");
    };
    assert_eq!(text.lines[0].to_string(), "callback line");
}

#[test]
fn run_preview_debounces_rapid_calls() {
    let mut app = app_with_one(Arc::new(TextPreviewItem));
    app.options.preview = Some("ignored".to_string());
    // A fresh spawn timestamp triggers the debounce early-return.
    app.last_preview_spawn = Instant::now();
    app.pending_preview_run = false;

    let mut tui = test_tui();
    app.run_preview(&mut tui).unwrap();
    assert!(app.pending_preview_run);
}

/// A preview that uses the matched items must follow them, even if the current item stays the same.
#[test]
fn new_results_refresh_only_the_previews_that_use_them() {
    for (preview, refreshed) in [("echo {*}", true), ("echo {}", false)] {
        let mut app = app_with_items(&["ab", "b"]);
        app.options.preview = Some(preview.to_string());
        app.last_preview_spawn = past_instant(Duration::from_secs(1));
        app.run_preview(&mut test_tui()).unwrap();
        app.input.value = "a".to_string();
        app.restart_matcher(true);
        while !app.matcher_control.stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }

        let _ = render(&mut app, 80, 24);

        assert_eq!(app.item_list.selected().unwrap().text(), "ab");
        assert_eq!(app.expand_cmd("{*}", false), "ab");
        assert_eq!(app.pending_preview_run, refreshed, "{preview}");
    }
}

/// A [`SkimItem`] whose own preview command uses the matched items.
#[derive(Debug)]
struct MatchedPreviewItem;
impl SkimItem for MatchedPreviewItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed("a")
    }
    fn preview(&self, _: PreviewContext) -> ItemPreview {
        ItemPreview::Command("echo {*}".to_string())
    }
}

#[test]
fn new_results_refresh_item_previews_that_use_them() {
    let mut app = app_with_one(Arc::new(MatchedPreviewItem));
    app.options.preview = Some("ignored".to_string());
    app.last_preview_spawn = past_instant(Duration::from_secs(1));
    app.run_preview(&mut test_tui()).unwrap();
    app.item_pool.append(vec![Arc::new("b".to_string())]);
    app.restart_matcher(true);
    while !app.matcher_control.stopped() {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!app.pending_preview_run);

    let _ = render(&mut app, 80, 24);

    assert_eq!(app.item_list.selected().unwrap().text(), "a");
    assert!(app.pending_preview_run);
}

/// Nothing is matched yet with `--min-query-length`, and there is no current item.
#[test]
fn matched_previews_run_on_the_first_render() {
    for (preview, runs) in [("echo {*}", true), ("echo {}", false)] {
        let mut app = App::default();
        app.options.preview = Some(preview.to_string());
        app.last_preview_spawn = past_instant(Duration::from_secs(1));
        let _ = render(&mut app, 80, 24);
        assert_eq!(app.pending_preview_run, runs, "{preview}");

        app.run_preview(&mut test_tui()).unwrap();
        let _ = render(&mut app, 80, 24);
        assert!(!app.pending_preview_run, "{preview}");
    }
}

/// `--min-query-length` clears the list without a new matcher result.
#[test]
fn cleared_list_refreshes_matched_previews_once() {
    let mut app = app_with_items(&["a", "b"]);
    app.options.preview = Some("echo {*}".to_string());
    app.last_preview_spawn = past_instant(Duration::from_secs(1));
    let mut tui = test_tui();
    app.run_preview(&mut tui).unwrap();
    let _ = render(&mut app, 80, 24);
    assert!(!app.pending_preview_run);

    app.options.min_query_length = Some(3);
    app.restart_matcher(true);
    let _ = render(&mut app, 80, 24);
    assert!(app.pending_preview_run);

    app.last_preview_spawn = past_instant(Duration::from_secs(1));
    app.run_preview(&mut tui).unwrap();
    let _ = render(&mut app, 80, 24);
    assert!(!app.pending_preview_run);
}

/// A [`SkimItem`] whose preview is positioned inline text (`TextWithPos`).
#[derive(Debug)]
struct PositionedTextItem;

impl SkimItem for PositionedTextItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed("item")
    }
    fn preview(&self, _ctx: PreviewContext) -> ItemPreview {
        use crate::tui::Size as PreviewSize;
        ItemPreview::TextWithPos(
            "a\nb\nc\nd\ne\n".to_string(),
            crate::PreviewPosition {
                v_scroll: PreviewSize::Fixed(2),
                v_offset: PreviewSize::Fixed(0),
                h_scroll: PreviewSize::Fixed(1),
                h_offset: PreviewSize::Fixed(0),
            },
        )
    }
}

#[test]
fn from_options_single_reader_and_matcher_flags() {
    use crate::options::FeatureFlag;
    let theme = Arc::new(crate::theme::ColorTheme::default());
    let mut options = SkimOptions::default();
    options.flags = vec![FeatureFlag::SingleReader, FeatureFlag::SingleMatcher];
    options.threads = Some(3);
    let app = App::from_options(options, theme, String::new());
    assert_eq!(app.reader_pool.num_threads(), 1);
    assert_eq!(app.matcher_pool.num_threads(), 1);
}

#[test]
fn from_options_threads_sets_matcher_pool_size() {
    let mut options = SkimOptions::default();
    options.threads = Some(3);
    let app = App::from_options(options, Arc::default(), String::new());
    let available = NUM_THREADS.saturating_sub(app.reader_pool.num_threads()).max(1);
    assert_eq!(app.matcher_pool.num_threads(), 3.min(available));
    assert_eq!(
        app.reader_pool.num_threads(),
        thread_pool::partition_threads(*NUM_THREADS).0
    );
}

#[test]
fn from_options_caps_threads_at_the_zero_thread_budget() {
    for flags in [vec![], vec![crate::options::FeatureFlag::SingleReader]] {
        let count = |threads| {
            let mut options = SkimOptions::default();
            options.threads = Some(threads);
            options.flags.clone_from(&flags);
            App::from_options(options, Arc::default(), String::new())
                .matcher_pool
                .num_threads()
        };
        assert_eq!(count(u16::MAX), count(0));
    }
}

#[test]
fn from_options_zero_threads_uses_threads_the_reader_does_not_use() {
    let mut options = SkimOptions::default();
    options.threads = Some(0);
    let app = App::from_options(options, Arc::default(), String::new());
    let free = NUM_THREADS.saturating_sub(app.reader_pool.num_threads()).max(1);
    assert_eq!(app.matcher_pool.num_threads(), free);

    let mut options = SkimOptions::default();
    options.threads = Some(0);
    options.flags = vec![crate::options::FeatureFlag::SingleReader];
    let app = App::from_options(options, Arc::default(), String::new());
    assert_eq!(app.reader_pool.num_threads(), 1);
    assert_eq!(app.matcher_pool.num_threads(), NUM_THREADS.saturating_sub(1).max(1));
}

#[test]
fn run_preview_renders_positioned_text() {
    let mut app = app_with_one(Arc::new(PositionedTextItem));
    app.options.preview = Some("ignored".to_string());
    app.preview.rows = 100;
    app.preview.cols = 100;
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    app.run_preview(&mut tui).unwrap();
    // The positioned text applied a vertical scroll offset.
    assert_eq!(app.preview.scroll_y, 2);
}

/// A positioned-text preview using `Neg`/`Percent` size variants, complementing
/// `PositionedTextItem` (Fixed) to cover the remaining position-offset arms.
#[derive(Debug)]
struct PositionedTextNegPercentItem;

impl SkimItem for PositionedTextNegPercentItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed("item")
    }
    fn preview(&self, _ctx: PreviewContext) -> ItemPreview {
        use crate::tui::Size as PreviewSize;
        ItemPreview::TextWithPos(
            "a\nb\nc\n".to_string(),
            crate::PreviewPosition {
                v_scroll: PreviewSize::Neg(2),
                v_offset: PreviewSize::Percent(50),
                h_scroll: PreviewSize::Neg(3),
                h_offset: PreviewSize::Percent(25),
            },
        )
    }
}

#[test]
fn run_preview_positioned_text_neg_and_percent_offsets() {
    let mut app = app_with_one(Arc::new(PositionedTextNegPercentItem));
    app.options.preview = Some("ignored".to_string());
    app.preview.rows = 40;
    app.preview.cols = 40;
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    // Exercises the Neg (v_scroll/h_scroll) and Percent (v_offset/h_offset) arms.
    app.run_preview(&mut tui).unwrap();
    // h_scroll = cols(40) - 3 = 37, plus h_offset = 25% of 40 = 10 → 47.
    assert_eq!(app.preview.scroll_x, 47);
}

#[cfg(unix)]
#[test]
fn all_command_preview_variants_receive_state_without_shell_expansion() {
    struct EnvPreviewItem(String, bool);
    impl SkimItem for EnvPreviewItem {
        fn text(&self) -> std::borrow::Cow<'_, str> {
            "item".into()
        }
        fn preview(&self, _: PreviewContext) -> ItemPreview {
            if self.1 {
                ItemPreview::CommandWithPos(self.0.clone(), crate::PreviewPosition::default())
            } else {
                ItemPreview::Command(self.0.clone())
            }
        }
    }

    for variant in 0..3 {
        let output = tempfile::NamedTempFile::new().unwrap();
        let cmd = format!(
            "printf '%s|%s|%s' \"$SKIM_QUERY\" \"$FZF_QUERY\" \"$SKIM_CURRENT_ITEM\" > {}",
            shlex::try_quote(output.path().to_str().unwrap()).unwrap(),
        );
        let item: Arc<dyn SkimItem> = if variant == 0 {
            Arc::new("item".to_string())
        } else {
            Arc::new(EnvPreviewItem(cmd.clone(), variant == 2))
        };
        let mut app = app_with_one(item);
        app.options.preview = Some(cmd);
        app.input.value = "é ' \" $HOME; $(false)\nline".to_string();
        app.last_preview_spawn = past_instant(Duration::from_secs(1));
        let expected = format!("{0}|{0}|item", app.input.value);
        let mut tui = test_tui();
        app.run_preview(&mut tui).unwrap();
        let started = Instant::now();
        let received = loop {
            if std::fs::read_to_string(output.path()).unwrap() == expected {
                break true;
            }
            if started.elapsed() >= Duration::from_secs(2) {
                break false;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        app.preview.kill();
        app.preview.thread_handle.take().unwrap().join().unwrap();
        assert!(received, "preview variant {variant} did not receive the snapshot");
    }
}

/// A [`SkimItem`] whose preview runs a shell command.
#[derive(Debug)]
struct CommandPreviewItem;

impl SkimItem for CommandPreviewItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed("item")
    }
    fn preview(&self, _ctx: PreviewContext) -> ItemPreview {
        ItemPreview::Command("echo hi".to_string())
    }
}

#[test]
fn run_preview_spawns_command() {
    let mut app = app_with_one(Arc::new(CommandPreviewItem));
    app.options.preview = Some("ignored".to_string());
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    // The Command preview spawns a PTY child without error.
    app.run_preview(&mut tui).unwrap();
    assert!(app.preview.thread_handle.is_some());
    app.preview.kill();
}

/// A [`SkimItem`] whose preview runs a command and applies a position.
#[derive(Debug)]
struct CommandWithPosPreviewItem;

impl SkimItem for CommandWithPosPreviewItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed("item")
    }
    fn preview(&self, _ctx: PreviewContext) -> ItemPreview {
        use crate::tui::Size as PreviewSize;
        ItemPreview::CommandWithPos(
            "echo hi".to_string(),
            crate::PreviewPosition {
                v_scroll: PreviewSize::Percent(50),
                v_offset: PreviewSize::Neg(1),
                h_scroll: PreviewSize::Percent(50),
                h_offset: PreviewSize::Fixed(2),
            },
        )
    }
}

#[test]
fn run_preview_spawns_command_with_position() {
    let mut app = app_with_one(Arc::new(CommandWithPosPreviewItem));
    app.options.preview = Some("ignored".to_string());
    app.preview.rows = 40;
    app.preview.cols = 40;
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    // Exercises the CommandWithPos position-offset arithmetic (Percent/Neg/Fixed).
    app.run_preview(&mut tui).unwrap();
    // v_scroll = 50% of 40 rows = 20, then v_offset (Neg(1) → 39) scrolls further.
    assert!(app.preview.scroll_y >= 20);
    // h_scroll(50% of 40 = 20) + h_offset(2) = 22.
    assert_eq!(app.preview.scroll_x, 22);
    app.preview.kill();
}

/// A command-with-position preview using the `Neg`/`Percent`/`Fixed` variants
/// not covered by [`CommandWithPosPreviewItem`].
#[derive(Debug)]
struct CommandWithPosNegItem;

impl SkimItem for CommandWithPosNegItem {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed("item")
    }
    fn preview(&self, _ctx: PreviewContext) -> ItemPreview {
        use crate::tui::Size as PreviewSize;
        ItemPreview::CommandWithPos(
            "echo hi".to_string(),
            crate::PreviewPosition {
                v_scroll: PreviewSize::Neg(5),
                v_offset: PreviewSize::Percent(50),
                h_scroll: PreviewSize::Neg(4),
                h_offset: PreviewSize::Neg(2),
            },
        )
    }
}

#[test]
fn run_preview_command_with_position_neg_and_percent() {
    let mut app = app_with_one(Arc::new(CommandWithPosNegItem));
    app.options.preview = Some("ignored".to_string());
    app.preview.rows = 40;
    app.preview.cols = 40;
    app.last_preview_spawn = past_instant(Duration::from_secs(1));

    let mut tui = test_tui();
    // Covers the Neg v_scroll/h_scroll, Percent v_offset, and Neg h_offset arms.
    app.run_preview(&mut tui).unwrap();
    // h_scroll = cols(40) - 4 = 36, plus h_offset = cols(40) - 2 = 38 → 74.
    assert_eq!(app.preview.scroll_x, 74);
    app.preview.kill();
}

#[test]
fn focus_event_tracks_packed_row_identity() {
    let mut app = App::from_options(SkimOptions::default(), Arc::default(), String::new());
    let batch = |text| crate::SkimItemBatch::plain(crate::helper::item::TextPage::from_lines([text].into_iter(), 1));
    let show_results = |app: &mut App| {
        app.restart_matcher(true);
        app.item_list.apply_processed(app.item_list.take_processed().unwrap());
    };
    app.item_pool.append_batch(&batch("a"));
    show_results(&mut app);
    assert!(app.take_focus_event().is_some());
    assert!(app.take_focus_event().is_none());

    app.item_pool.append_batch(&batch("b"));
    show_results(&mut app);
    assert!(app.take_focus_event().is_none(), "appending must preserve row identity");

    let old = app.item_pool.clear_pages();
    app.item_list.detach_from_pool(&app.item_pool, old);
    assert!(app.take_focus_event().is_none(), "the old row is still on display");
    app.item_pool.append_batch(&batch("a"));
    show_results(&mut app);
    assert!(
        app.take_focus_event().is_some(),
        "a reload replaces the row even if its text is the same"
    );
}

#[test]
fn focus_event_tracks_custom_item_identity() {
    let mut app = app_with_items(&["a"]);
    assert!(app.take_focus_event().is_some());
    assert!(app.take_focus_event().is_none());
    // A reload can bring a different custom item with the same text and index.
    app.last_focused = Some(MatchedItem::new(Arc::new("a".to_string()), 0, 0));
    assert!(app.take_focus_event().is_some());
}
