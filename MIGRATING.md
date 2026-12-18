# Migrating

## to 6.0

### Library

- **Features:** `frizbee` and `image` are no longer default features. Enable them to keep
  `FrizbeeMatcher`, `FuzzyAlgorithm::Frizbee`, `SkimOptions::image` and `ImageProtocol`.
- **`MatchedItem`:**
  - `item.rank.index` / `item.rank.score` → `item.index` / `item.score`.
  - The `matched_range` field is removed. Use `item.match_result()` (it is `None` for items without an engine,
    such as `MatchedItem::new` or popup results).
  - Use `item.rank()` to get the full `Rank`.
  - `MatchedItem::new(item, rank, range, &builder)` → `MatchedItem::new(item, index, score)`.
  - The `Ord` / `PartialOrd` impls, `sorted_merge` and `merge_into_sorted` are removed. Use
    `MatchEntry::new(&rank, &builder)` and `MatchEntry::merge_sorted`.
- **`MatchRange`** is now a struct (also in `skim::match_range`):
  - `ByteRange(a, b)` → `MatchRange::from_byte_range(&text, a..b)`.
  - `CharRange(a, b)` → `MatchRange::from_char_range(a..b)`.
  - `Chars(v)` → `MatchRange::from_char_indices(v)`.
  - Read it with `spans()`, `char_indices()` (yields `(index, term)`) or `bounds()`.
  - `MatchResult::range_char_indices(&text)` → `result.matched_range.char_indices().map(|(i, _)| i)`.
- **`DisplayContext`** (custom `SkimItem::display`):
  - `Matches` is removed. `matches` is now an `Option<MatchRange>`: `Matches::None` → `None`.
  - The `matched_style` field → `matched_styles: Arc<[Style]>`. Use `matched_style()`, `set_matched_style()`
    or `matched_style_for(term)`.
  - Use `skim::highlight(...)` or `to_line` instead of your own loop over the `Matches` variants.
- **`ColorTheme`** is no longer `Copy`. `matched` and `current_match` are `Arc<[Style]>`: use
  `matched()` / `set_matched()` and `current_match()` / `set_current_match()`.
- **`MatchEngine`:** `match_rank` is new and optional. Skim calls it for each item, and calls
  `match_item` only for the visible rows, on the UI thread. Override `match_rank` if your ranges
  are costly to compute. It must return the same rank as `match_item`.
- **`SkimItemSender` / `SkimItemReceiver`** carry a `SkimItemBatch`: `sender.send(items)` →
  `sender.send(items.into())`. Iterate a received batch by value, or give it to `ItemPool::append_batch`.
- **`ItemPool`:**
  - `clear()` returns the removed items.
  - `with_items` gives an `&ItemPoolItems`. Use `get(i)` / `iter()`: they return owned `Arc`s, so remove `.cloned()`.
    Compare items by index, not by pointer.
  - `ItemPoolGuard` is removed.
- **`ItemList::append`** takes `(&pool, &mut Vec<MatchEntry>)`.
- **`Event::RunExecute(cmd)`** → `Event::RunExecute(cmd, env, unset_env)`.
- Forward received reloads to `Skim::handle_queued_event` rather than extracting the command and
  calling `Skim::handle_reload`; the queued reload can carry an environment snapshot.
- **`SKIM_KEY` / `FZF_KEY`** in execute, execute-silent, and reload commands now report the real key
  that triggered the action when known, even if a later key was already received.
- **`SkimWidget`** is private. `Header` and `ItemList` no longer have `from_options`, `render` or `_default`.
- **`Action` and `Event`** have a new `ToggleZoom` variant. Add it to exhaustive matches.
- **The TUI event channel** carries `QueuedEvent`. For a raw sender such as `Skim::event_sender()`,
  use `sender.send(event.into())`. With a `Tui`, use `tui.queue_event(event)` for a non-blocking send.
  Custom event loops can receive with `Tui::next` or `Tui::try_next` and pass the envelope to
  `Skim::handle_queued_event` to preserve its dispatch requirements. Loops that use `App` without
  `Skim` can use `App::handle_queued_event` for events other than reload. Inspect `queued.data` to
  match on the event payload.
- **`DisplayContext::default()`** has a width of 80 and one default matched style (before: a width of 0 and
  no matched style).
- **Allocator:** when skim runs, it sets the mimalloc purge delay of the process to 10 ms. Set
  `MIMALLOC_PURGE_DELAY` to keep your own value.

### CLI

- **Default build:** `--algo frizbee` and `--image` are removed from the default build. Build with
  `--features frizbee` and/or `--features image` to keep them.
- **`sk-tmux`** is removed. Use `sk --tmux`. The Vim plugin now opens a popup (tmux 3.3 or later), not a split pane. Use native `tmux` layout strings such as `bottom,40%` instead of custom `sk-tmux` command-line flags.
- **`--threads`** sets the matcher thread count. Skim caps it at the number of threads the reader does not use (the count selected by `--threads=0`).
- **`--margin`, `--no-clear`, `--no-clear-start`, `--no-color`, `--phony`, `--literal`, `--scroll-off`, `--ghost`,
  `--preview-label` and `--no-multi-line`** now do something (5.9 accepted them and ignored them).
  An invalid `--margin` value is now an error.
- **`alt-z`** is bound to the new `toggle-zoom` action by default. Your own `--bind` for `alt-z` still has priority.
- **`_SKIM_POPUP`** in the popup process holds the backend and process ID, for example `tmux:12345`, not `1`.
- **`--normalize`:** a character that normalizes to nothing (such as a standalone combining mark) inside a match
  is no longer highlighted.
- **`--listen`** accepts only clients that run as the same user. On Windows, Linux, Android, and BSDs (including macOS), `--remote` also checks the listener's owner before sending actions.
- **Child commands** (`--preview`, `execute`, `reload`) now get `SKIM_*` and `FZF_*` state variables. Values
  inherited from an outer skim or fzf are removed. See ENVIRONMENT VARIABLES in `man sk`.
- **`--print-current`** strips ANSI codes from the current item, like the other output. Use `--no-strip-ansi`
  to keep them.
- **`--split-match`:** spaces around the query delimiter are ignored (`a:b`, `a: b` and `a : b` are the same).
  Each term before the delimiter matches the part of the item before its delimiter.
- **Catppuccin themes** now use a different color for each query term.
- **PTY preview:** `ESC[2J` now pushes the screen into the scrollback, it does not erase it.
- **History files** (`--history`, `--cmd-history`) no longer get an empty last entry for an empty query,
  and the size limit is always applied (`0` gives an empty file).
