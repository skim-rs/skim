use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use indexmap::IndexSet;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{
    Block, Borders, Clear, List, ListDirection, ListItem, Scrollbar, ScrollbarOrientation, ScrollbarState,
    StatefulWidget, Widget,
};
use regex::Regex;

use crate::item::{ItemPool, ItemPoolItems, MatchEntry, MatchedItem};
use crate::matcher::MatchList;
use crate::options::feature_flag;
use crate::theme::ColorTheme;
use crate::tui::BorderType;
use crate::tui::item_renderer::ItemRenderer;
use crate::tui::options::TuiLayout;
use crate::tui::widget::{SkimRender, SkimWidget};
use crate::{MatchEngine, MatchRange, Selector, SkimItem, SkimOptions};

enum ItemSource {
    Pool(Arc<ItemPool>),
    Detached(ItemPoolItems),
}

impl Default for ItemSource {
    fn default() -> Self {
        Self::Detached(ItemPoolItems::default())
    }
}

impl ItemSource {
    fn get(&self, index: usize) -> Option<Arc<dyn SkimItem>> {
        match self {
            Self::Pool(pool) => pool.get(index),
            Self::Detached(items) => items.get(index),
        }
    }

    fn with_items<R>(&self, f: impl FnOnce(&ItemPoolItems) -> R) -> R {
        match self {
            Self::Pool(pool) => pool.with_items(f),
            Self::Detached(items) => f(items),
        }
    }
}

/// Empty query: all the first `len` items are matched, with no stored entries.
#[derive(Clone, Copy)]
pub(crate) struct AllItems {
    pub(crate) len: usize,
    /// Highest index first (for example with `--tac`).
    pub(crate) descending: bool,
}

/// A complete result list ready for rendering.
pub(crate) struct ProcessedItems {
    pub(crate) items: Arc<MatchList>,
    /// Set instead of `items` for the empty query.
    pub(crate) all: Option<AllItems>,
    pub(crate) pool: Arc<ItemPool>,
    pub(crate) prepended: usize,
    pub(crate) generation: usize,
    /// Computes highlights for the displayed items.
    pub(crate) engine: Arc<dyn MatchEngine>,
}

fn listed_index(items: &MatchList, all: Option<AllItems>, position: usize) -> Option<(usize, i32)> {
    match all {
        Some(all) if position < all.len => Some((
            if all.descending {
                all.len - 1 - position
            } else {
                position
            },
            0,
        )),
        Some(_) => None,
        None => items.get(position),
    }
}

/// Widget for displaying and managing the list of filtered items
#[allow(clippy::struct_excessive_bools)]
pub struct ItemList {
    /// The listed items, unless `all` is set. Read them with `len` and `get`.
    items: Arc<MatchList>,
    /// Empty query: the listed items are all the items of the pool.
    all: Option<AllItems>,
    source: ItemSource,
    displayed_generation: Option<usize>,
    pub(crate) no_sort: bool,
    pub(crate) selection: IndexSet<MatchedItem>,
    pub(crate) processed_items: Arc<Mutex<Option<ProcessedItems>>>,
    pub(crate) matcher_generation: Arc<AtomicUsize>,
    /// Engine of the displayed items; computes their highlights at render time
    engine: Option<Arc<dyn MatchEngine>>,
    /// Highlights of the visible rows, by input index.
    pub(crate) highlights: HashMap<usize, Option<MatchRange>>,
    pub(crate) direction: ListDirection,
    pub(crate) offset: usize,
    /// How many leading sub-lines of items[offset] have been scrolled off the top.
    /// Counts terminal rows when items wrap, and logical lines otherwise.
    sub_offset: usize,
    pub(crate) current: usize,
    pub(crate) height: u16,
    container_width: usize,
    pub(crate) theme: std::sync::Arc<crate::theme::ColorTheme>,
    pub(crate) multi_select: bool,
    reserved: usize,
    pub(crate) no_hscroll: bool,
    pub(crate) ellipsis: String,
    pub(crate) keep_right: bool,
    pub(crate) skip_to_pattern: Option<Regex>,
    pub(crate) tabstop: usize,
    selector: Option<Rc<dyn Selector>>,
    pre_select_target: usize, // How many items we want to pre-select
    no_clear_if_empty: bool,
    interactive: bool,         // Whether we're in interactive mode
    showing_stale_items: bool, // True when displaying old items due to no_clear_if_empty
    pub(crate) keep_on_reload: bool,
    pub(crate) manual_hscroll: i32, // Manual horizontal scroll offset for ScrollLeft/ScrollRight
    pub(crate) selector_icon: String,
    pub(crate) multi_select_icon: String,
    cycle: bool,
    /// Items to keep visible above and below the cursor (`--scroll-off`)
    pub(crate) scroll_off: usize,
    pub(crate) wrap: bool,
    /// When Some, split item text on this separator and show each part on its own line
    pub(crate) multiline: Option<String>,
    /// Border type
    pub border: BorderType,
    /// When true, prepend each item's match score to its display text
    pub(crate) show_score: bool,
    pub(crate) show_index: bool,
    /// When true, highlight the entire current line (not just the matched text)
    pub(crate) highlight_line: bool,
    /// Scrollbar display configuration
    pub(crate) scrollbar_thumb: String,
}

impl Default for ItemList {
    fn default() -> Self {
        Self::default_inner()
    }
}

impl ItemList {
    fn cursor(&self) -> usize {
        self.current
    }

    /// Number of listed items
    #[must_use]
    pub fn len(&self) -> usize {
        self.all.map_or(self.items.len(), |all| all.len)
    }

    /// Whether no item is listed
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The listed item at `position`
    #[must_use]
    pub fn get(&self, position: usize) -> Option<MatchedItem> {
        let (index, score) = listed_index(&self.items, self.all, position)?;
        Some(MatchedItem::with_engine(
            self.source.get(index)?,
            index,
            score,
            self.engine.clone(),
        ))
    }

    pub(crate) fn try_for_each<E>(&self, mut f: impl FnMut(&dyn SkimItem, i32) -> Result<(), E>) -> Result<(), E> {
        // Snapshot the shared pages so the callback can block without holding the pool lock.
        let source = self.source.with_items(Clone::clone);
        for position in 0..self.len() {
            let (index, score) = listed_index(&self.items, self.all, position).unwrap();
            source.with_item(index, |item| f(item, score)).transpose()?;
        }
        Ok(())
    }

    fn resolve_range(&self, positions: Range<usize>) -> Vec<MatchedItem> {
        let mut resolved = Vec::with_capacity(positions.len());
        self.source.with_items(|source| {
            resolved.extend(positions.filter_map(|position| {
                let (index, score) = listed_index(&self.items, self.all, position)?;
                Some(MatchedItem::with_engine(
                    source.get(index)?,
                    index,
                    score,
                    self.engine.clone(),
                ))
            }));
        });
        resolved
    }

    pub(crate) fn resolve_all(&self) -> Vec<MatchedItem> {
        self.resolve_range(0..self.len())
    }

    /// Retain the old storage when the pool is cleared but the list stays visible.
    pub(crate) fn detach_from_pool(&mut self, pool: &Arc<ItemPool>, old: ItemPoolItems) {
        if matches!(&self.source, ItemSource::Pool(source) if Arc::ptr_eq(source, pool)) {
            self.source = ItemSource::Detached(old);
        }
    }

    pub(crate) fn take_processed(&self) -> Option<ProcessedItems> {
        let pending = self
            .processed_items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        pending.filter(|result| result.generation == self.matcher_generation.load(Ordering::Acquire))
    }

    pub(crate) fn apply_processed(&mut self, processed: ProcessedItems) {
        let same_generation = self.displayed_generation == Some(processed.generation);
        let added = if same_generation {
            processed.all.map_or(processed.prepended, |all| {
                all.len.saturating_sub(self.len()) * usize::from(all.descending)
            })
        } else {
            0
        };
        self.items = processed.items;
        self.all = processed.all;
        self.source = ItemSource::Pool(processed.pool);
        self.displayed_generation = Some(processed.generation);
        if !same_generation {
            self.sub_offset = 0;
        }
        if added > 0 || self.all.is_some() {
            self.keep_focus_after_prepend(added);
        } else if !self.no_sort {
            self.sub_offset = 0;
        }
        self.showing_stale_items = false;
        self.engine = Some(processed.engine);
        self.highlights.clear();
    }

    #[cfg(test)]
    pub(crate) fn set_test_items(&mut self, pool: &Arc<ItemPool>, items: &[&str]) {
        use crate::Rank;
        use crate::item::RankBuilder;

        self.clear_items();
        let start = pool.append(
            items
                .iter()
                .map(|&s| Arc::new(s.to_owned()) as Arc<dyn SkimItem>)
                .collect(),
        ) - items.len();
        let builder = RankBuilder::default();
        let mut entries = (start..start + items.len())
            .map(|index| {
                MatchEntry::new(
                    &Rank {
                        index: i32::try_from(index).unwrap(),
                        ..Rank::default()
                    },
                    &builder,
                )
            })
            .collect();
        self.append(pool, &mut entries);
    }

    #[cfg(test)]
    pub(crate) fn from_texts(texts: &[&str]) -> Self {
        let mut list = Self::default();
        list.set_test_items(&Arc::default(), texts);
        list
    }

    /// Returns the count of items for status display.
    ///
    /// This may differ from `items.len()` when `no_clear_if_empty` is active and showing stale items
    #[must_use]
    pub fn count(&self) -> usize {
        if self.showing_stale_items { 0 } else { self.len() }
    }

    /// Returns the currently selected item, if any
    #[must_use]
    pub fn selected(&self) -> Option<MatchedItem> {
        self.get(self.cursor()).filter(|i| !i.item.disabled())
    }

    /// Appends entries from `pool`. An existing list from another source, or an
    /// empty-query view of the pool, is updated only by the matcher.
    pub fn append(&mut self, pool: &Arc<ItemPool>, items: &mut Vec<MatchEntry>) {
        if self.is_empty() {
            self.source = ItemSource::Pool(Arc::clone(pool));
        }
        if self.all.is_none() && matches!(&self.source, ItemSource::Pool(source) if Arc::ptr_eq(source, pool)) {
            Arc::make_mut(&mut self.items).append(items);
            self.showing_stale_items = false;
        }
    }

    /// `added` items were put before the list: stay at the head if the cursor
    /// is there, else keep the focused item.
    fn keep_focus_after_prepend(&mut self, added: usize) {
        if self.current == 0 {
            self.offset = 0;
            self.sub_offset = 0;
        } else {
            self.current = self.current.saturating_add(added);
            self.offset = self.offset.saturating_add(added);
        }
    }

    fn pre_select(&mut self) {
        // Resolve in batches so we stop at the target without holding the pool lock
        // during calls to a custom selector.
        const BATCH: usize = 256;
        let Some(selector) = &self.selector else { return };
        if !self.multi_select {
            return;
        }
        for start in (0..self.len()).step_by(BATCH) {
            if self.selection.len() >= self.pre_select_target {
                return;
            }
            let items = self.resolve_range(start..(start + BATCH).min(self.len()));
            for (index, item) in (start..).zip(items) {
                if selector.should_select(index, item.item.as_ref()) {
                    self.selection.insert(item);
                    if self.selection.len() >= self.pre_select_target {
                        return;
                    }
                }
            }
        }
    }

    /// Toggles the selection state of the item at the given index
    pub fn toggle_at(&mut self, index: usize) {
        let Some(item) = self.get(index) else {
            return;
        };
        trace!("Toggled item {} at index {}", item.text(), index);
        toggle_item(&mut self.selection, item);
        trace!(
            "Selection is now {:#?}",
            self.selection.iter().map(|item| item.item.text()).collect::<Vec<_>>()
        );
    }
    /// Toggles the selection state of the currently selected item
    pub fn toggle(&mut self) {
        self.toggle_at(self.cursor());
    }
    /// Toggles the selection state of all items
    pub fn toggle_all(&mut self) {
        for position in 0..self.len() {
            if let Some(item) = self.get(position) {
                toggle_item(&mut self.selection, item);
            }
        }
    }

    /// Add row at cursor to selection
    pub fn select(&mut self) {
        debug!("{}", self.cursor());
        self.select_row(self.cursor());
    }

    /// Add row to selection
    pub fn select_row(&mut self, index: usize) {
        if let Some(item) = self.get(index).filter(|item| !item.disabled()) {
            self.selection.insert(item);
        }
    }
    /// Selects all items
    pub fn select_all(&mut self) {
        for position in 0..self.len() {
            self.select_row(position);
        }
    }
    /// Clears all selections
    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }
    /// Clears all items from the list
    pub fn clear(&mut self) {
        self.clear_items();
        self.selection.clear();
    }

    pub(crate) fn clear_items(&mut self) {
        self.items = Arc::default();
        self.all = None;
        self.source = ItemSource::default();
        self.displayed_generation = None;
        self.engine = None;
        self.highlights.clear();
        self.current = 0;
        self.offset = 0;
        self.sub_offset = 0;
        self.showing_stale_items = false;
        self.keep_on_reload = false;
    }
    /// Scrolls the list by `rows` terminal rows, counting each item's sub-lines.
    /// Positive = toward higher indices (up the screen in default layout).
    pub fn scroll_by_rows(&mut self, rows: i32) {
        if self.reserved >= self.len() || rows == 0 {
            return;
        }
        let total = self.len();
        let reserved = self.reserved;

        if rows > 0 {
            let mut remaining = rows.unsigned_abs() as usize;
            let mut idx = self.current;
            while remaining > 0 && idx + 1 < total {
                idx += 1;
                let row_count = self.item_row_count(idx);
                remaining = remaining.saturating_sub(row_count);
            }
            self.current = idx;
        } else {
            let mut remaining = rows.unsigned_abs() as usize;
            let mut idx = self.current;
            while remaining > 0 && idx > reserved {
                let row_count = self.item_row_count(idx);
                remaining = remaining.saturating_sub(row_count);
                idx -= 1;
            }
            self.current = idx.max(reserved);
        }
    }

    /// Scrolls the list by the given offset
    pub fn scroll_by(&mut self, offset: i32) {
        if self.reserved >= self.len() {
            return;
        }
        let reserved = i32::try_from(self.reserved).unwrap_or(0);
        let total = i32::try_from(self.len()).unwrap_or(i32::MAX);
        let mut new = i32::try_from(self.current).unwrap_or(0) + offset;
        if self.cycle {
            let n = total - reserved;
            new = reserved + (new + n - reserved) % n;
        } else {
            new = new.min(total - 1).max(reserved);
        }
        self.current = new.max(0).unsigned_abs() as usize;
        debug!("Scrolled to {}", self.current);
        debug!("Selection: {:?}", self.selection);
    }
    /// Selects the previous item in the list
    pub fn select_previous(&mut self) {
        self.scroll_by(-1);
    }
    /// Selects the next item in the list
    pub fn select_next(&mut self) {
        self.scroll_by(1);
    }
    /// Jump to the first selectable item (respecting reserved header lines)
    pub fn jump_to_first(&mut self) {
        if self.len() > self.reserved {
            self.current = self.reserved;
            self.offset = self.reserved;
            self.sub_offset = 0;
        }
    }
    /// Given a terminal row within the list's rendered inner area (0 = topmost row),
    /// return the index of the item that occupies that row, or `None` if the row is
    /// empty (e.g. fewer items than the available height).
    ///
    /// Respects `direction`: in `BottomToTop` layouts item `offset` occupies the
    /// bottom row, so row 0 (top) maps to the highest-indexed visible item.
    #[must_use]
    pub fn item_at_visual_row(&self, row: usize) -> Option<usize> {
        let available_rows = self.height as usize;
        if row >= available_rows || self.is_empty() {
            return None;
        }
        // In BottomToTop, flat_rows[0] is rendered at the BOTTOM terminal row.
        // Terminal row `r` from the top = flat_row index `available_rows - 1 - r`.
        let flat_row = match self.direction {
            ListDirection::BottomToTop => available_rows - 1 - row,
            ListDirection::TopToBottom => row,
        };
        // Walk items from `offset`, counting sub-lines, until we cover `flat_row`.
        let mut rows_counted = 0;
        for idx in self.offset..self.len() {
            let item_rows = if idx == self.offset {
                self.item_row_count(idx).saturating_sub(self.sub_offset)
            } else {
                self.item_row_count(idx)
            };
            rows_counted += item_rows;
            if rows_counted > flat_row {
                return Some(idx);
            }
            if rows_counted >= available_rows {
                break;
            }
        }
        None
    }

    /// Jump to the last item in the list
    pub fn jump_to_last(&mut self) {
        if !self.is_empty() {
            self.current = self.len().saturating_sub(1);
            self.sub_offset = 0;
        }
    }

    /// Number of terminal rows item at `index` occupies.
    ///
    /// When `--multiline` is active this is the number of sub-lines produced by
    /// splitting on the separator; otherwise every item is exactly 1 row.
    fn item_row_count(&self, index: usize) -> usize {
        if self.wrap
            && let Some(item) = self.get(index)
        {
            let range = self.highlights.get(&item.index);
            let computed = range
                .is_none()
                .then(|| item.match_result().map(|result| result.matched_range));
            let range = range.or(computed.as_ref()).and_then(Option::as_ref);
            return ItemRenderer::new_for(self, self.container_width)
                .render_item(
                    &item,
                    range,
                    index == self.current,
                    self.selection.contains(&item),
                    0,
                    usize::MAX,
                    0,
                    &mut Vec::new(),
                )
                .max(1);
        }
        if let Some(sep) = self.multiline.as_deref()
            && let Some(item) = self.get(index)
        {
            // Count the sub-lines the renderer shows, after it removes hidden fields.
            let text = item.item.text();
            match item.item.hidden_ranges() {
                Some(hidden) if !hidden.is_empty() => crate::helper::item::project_visible_text(&text, hidden)
                    .0
                    .split(sep)
                    .count(),
                _ => text.split(sep).count(),
            }
            .max(1)
        } else {
            1
        }
    }

    /// Moves the top of the viewport down only as far as necessary.
    fn advance_to_fit(&self, available_rows: usize) -> (usize, usize) {
        if self.current == self.offset {
            return (self.offset, if self.wrap { 0 } else { self.sub_offset });
        }
        if self.multiline.is_none() && !self.wrap {
            return (
                self.offset
                    .max(self.current.saturating_sub(available_rows.saturating_sub(1))),
                0,
            );
        }

        // Count backwards so even a long jump inspects only the rows that can fit.
        let mut offset = self.current;
        let mut rows = available_rows.saturating_sub(self.item_row_count(offset));
        while offset > self.offset && rows > 0 {
            offset -= 1;
            let height = self.item_row_count(offset);
            let skipped = if offset == self.offset { self.sub_offset } else { 0 };
            if height.saturating_sub(skipped) >= rows || offset == self.offset {
                return (offset, skipped.max(height.saturating_sub(rows)));
            }
            rows -= height;
        }
        (offset, 0)
    }
}

impl SkimWidget for ItemList {
    fn from_options(options: &SkimOptions, theme: Arc<ColorTheme>) -> Self {
        use crate::helper::selector::DefaultSkimSelector;
        use crate::util::read_file_lines;

        let skip_to_pattern = options
            .skip_to_pattern
            .as_ref()
            .and_then(|pattern| Regex::new(pattern).ok());

        // Build the selector from options and calculate pre-select target
        let (selector, pre_select_target) = if options.pre_select_n > 0
            || !options.pre_select_pat.is_empty()
            || !options.pre_select_items.is_empty()
            || options.pre_select_file.is_some()
            || options.selector.is_some()
        {
            if let Some(s) = options.selector.clone() {
                // For custom selectors, use a very large target (pre-select all matching)
                (Some(s), usize::MAX)
            } else {
                let mut preset_items: Vec<String> = options
                    .pre_select_items
                    .split('\n')
                    .filter(|s| !s.is_empty())
                    .map(std::string::ToString::to_string)
                    .collect();

                if let Some(ref pre_select_file) = options.pre_select_file
                    && let Ok(file_items) = read_file_lines(pre_select_file)
                {
                    preset_items.extend(file_items);
                }

                let selector = DefaultSkimSelector::default()
                    .first_n(options.pre_select_n)
                    .regex(&options.pre_select_pat)
                    .preset(preset_items.clone());

                // Only use a target for --pre-select-n
                // For pattern/items, the selector always returns the same matches regardless of timing
                let target = if options.pre_select_n > 0 {
                    options.pre_select_n
                } else {
                    usize::MAX // No target - keep selecting matching items
                };

                (Some(Rc::new(selector) as Rc<dyn Selector>), target)
            }
        } else {
            (None, 0)
        };

        let processed_items = Arc::new(Mutex::new(None));
        let matcher_generation = Arc::new(AtomicUsize::new(0));

        let interactive = options.interactive;
        let no_clear_if_empty = options.no_clear_if_empty;
        let multi_select = options.multi;

        // Spawn background processing thread with the appropriate configuration
        Self {
            processed_items,
            matcher_generation,
            engine: None,
            highlights: HashMap::new(),
            reserved: 0, // header_lines are now displayed in the Header widget, not ItemList
            direction: match options.layout {
                TuiLayout::Default => ratatui::widgets::ListDirection::BottomToTop,
                TuiLayout::Reverse | TuiLayout::ReverseList => ratatui::widgets::ListDirection::TopToBottom,
            },
            current: 0,
            theme,
            multi_select,
            no_hscroll: options.no_hscroll,
            ellipsis: options.ellipsis.clone(),
            keep_right: options.keep_right,
            skip_to_pattern,
            tabstop: options.tabstop.max(1),
            selector,
            pre_select_target,
            no_clear_if_empty,
            interactive,
            showing_stale_items: false,
            keep_on_reload: false,
            manual_hscroll: 0,
            items: Default::default(),
            all: None,
            source: ItemSource::default(),
            displayed_generation: None,
            no_sort: options.no_sort,
            selection: Default::default(),
            offset: Default::default(),
            sub_offset: 0,
            height: Default::default(),
            container_width: 0,
            selector_icon: options.selector_icon.clone(),
            multi_select_icon: options.multi_select_icon.clone(),
            cycle: options.cycle,
            scroll_off: options.scroll_off,
            wrap: options.wrap_items,
            multiline: options
                .multiline
                .clone()
                .map(|opt_m| opt_m.unwrap_or(String::from("\\n"))),
            border: options.border,
            show_score: feature_flag!(options, ShowScore),
            show_index: feature_flag!(options, ShowIndex),
            highlight_line: options.highlight_line,
            scrollbar_thumb: options.scrollbar.clone(),
        }
    }

    // The render function handles the full item list rendering pipeline; splitting
    // it into smaller helpers would require passing many parameters between them.
    #[allow(clippy::too_many_lines)]
    fn render(&mut self, area: ratatui::prelude::Rect, buf: &mut ratatui::prelude::Buffer) -> SkimRender {
        let this = &mut *self;

        // Calculate inner area if borders are enabled
        let inner_area = if this.border.is_some() {
            ratatui::layout::Rect {
                x: area.x + 1,
                y: area.y + 1,
                width: area.width.saturating_sub(2),
                height: area.height.saturating_sub(2),
            }
        } else {
            area
        };

        this.height = inner_area.height;
        let available_rows = inner_area.height as usize;
        let icon_width = this.selector_icon.chars().count() + this.multi_select_icon.chars().count();
        this.container_width = usize::from(inner_area.width).saturating_sub(icon_width);

        // Clamp current to valid range after any item list replacement.
        if this.is_empty() {
            this.current = 0;
            this.offset = 0;
        } else {
            this.current = this.current.min(this.len() - 1).max(this.reserved);
        }

        // `--scroll-off` counts items, not rows, with `--multiline`.
        let scroll_off = this.scroll_off.min(available_rows.saturating_sub(1) / 2);
        let top = this.current.saturating_sub(scroll_off).max(this.reserved);
        if top < this.offset {
            this.offset = top;
            this.sub_offset = 0;
        }
        // Keep the cursor visible even if the lookahead item fills the viewport.
        let current = this.current;
        this.current = (current + scroll_off).min(this.len().saturating_sub(1));
        let (offset, sub_offset) = this.advance_to_fit(available_rows);
        this.current = current;
        (this.offset, this.sub_offset) = if offset > current || (offset == current && sub_offset > 0) {
            this.advance_to_fit(available_rows)
        } else {
            (offset, sub_offset)
        };
        let initial_current = this.selected();

        let processed = this.take_processed();
        let items_updated = processed.is_some();
        let mut replaced_detached_items = false;
        if let Some(processed) = processed {
            let processed_len = processed.all.map_or(processed.items.len(), |all| all.len);
            debug!("Render: Got {processed_len} processed items");

            if !this.is_empty()
                && ((this.keep_on_reload && processed_len == 0)
                    || (this.interactive
                        && this.no_clear_if_empty
                        && (0..processed_len).all(|position| {
                            listed_index(&processed.items, processed.all, position)
                                .and_then(|(index, _)| processed.pool.get(index))
                                .is_none_or(|item| item.text().trim().is_empty())
                        })))
            {
                debug!("no_clear_if_empty: keeping {} old items for display", this.len());
                this.showing_stale_items = true;
            } else {
                replaced_detached_items = matches!(this.source, ItemSource::Detached(_));
                if this.keep_on_reload {
                    // Like 5.9, `--no-clear-if-empty` keeps the selection across reloads.
                    if this.no_clear_if_empty {
                        this.clear_items();
                    } else {
                        this.clear();
                    }
                }
                this.apply_processed(processed);
                this.pre_select();
            }
        }

        // The matcher only ranks items: compute the highlights of the visible
        // rows here, and reuse the ones of the previous frame.
        let mut highlights = HashMap::with_capacity(available_rows);
        let mut previous_highlights = std::mem::take(&mut this.highlights);
        let sub_offset = this.sub_offset;
        let renderer = ItemRenderer::new_for(this, this.container_width);

        let mut flat_rows: Vec<ListItem<'static>> = Vec::with_capacity(available_rows + 1);
        let mut rows_used = 0usize;

        for idx in this.offset..this.len() {
            if rows_used >= available_rows {
                break;
            }
            let Some(item) = this.get(idx) else { break };
            let item = &item;
            let is_current = idx == this.current;
            let is_selected = this.selection.contains(item);
            let skip_subs = if idx == this.offset { sub_offset } else { 0 };
            let matched_range = this.engine.as_ref().and_then(|engine| {
                let range = previous_highlights
                    .remove(&item.index)
                    .unwrap_or_else(|| engine.match_item(item.item.as_ref()).map(|result| result.matched_range));
                highlights.insert(item.index, range);
                highlights.get(&item.index).and_then(Option::as_ref)
            });
            rows_used += renderer.render_item(
                item,
                matched_range,
                is_current,
                is_selected,
                skip_subs,
                available_rows,
                rows_used,
                &mut flat_rows,
            );
        }

        this.highlights = highlights;
        let list = List::new(flat_rows).direction(this.direction).style(this.theme.normal);

        Widget::render(Clear, area, buf);

        // Render border if enabled
        if let Some(border_type) = this.border.into_ratatui() {
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(border_type)
                .border_style(this.theme.border);
            Widget::render(block, area, buf);
        }

        // We manage offset and selection styling ourselves, so render as a plain
        // Widget — this bypasses ratatui's get_items_bounds which can index out of
        // bounds on our pre-sliced flat_rows when the selected row is near the edge.
        Widget::render(list, inner_area, buf);

        // Render the scrollbar on top of the rightmost column of inner_area, but only
        // when there are more items than fit on screen (nothing to scroll → no bar).
        if !this.scrollbar_thumb.is_empty() && this.len() > available_rows {
            // Use offset directly as the scroll position for all layout directions:
            // offset == 0           → thumb at top    (beginning of content)
            // offset == max_offset  → thumb at bottom (end of content)
            // This matches conventional scrollbar behaviour regardless of list direction.
            let mut scrollbar_state = ScrollbarState::new(this.len()).position(this.current);
            // .viewport_content_length(available_rows);

            // Both Default and Custom use a thumb-only style (no track/begin/end arrows).
            // Default uses ▐ (right half-block), which gives a clean minimal look.
            // The thumb style is patched onto the cell of the row drawn beneath it.
            // The themed `scrollbar` color replaces the row's fg, so the thumb doesn't
            // take the current-line highlight's fg. Clearing every modifier first stops
            // a dim or bold item that reaches the rightmost column from dimming or
            // bolding the thumb. The bg stays the row's, so the current-line highlight
            // still spans the full width.
            let thumb_style = Style::new()
                .remove_modifier(Modifier::all())
                .patch(self.theme.scrollbar);
            let scrollbar: Scrollbar<'_> = Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .thumb_symbol(&self.scrollbar_thumb)
                .thumb_style(thumb_style)
                .track_symbol(None)
                .begin_symbol(None)
                .end_symbol(None);
            StatefulWidget::render(scrollbar, inner_area, buf, &mut scrollbar_state);
        }

        let run_preview = if let Some(curr) = self.selected()
            && let Some(prev) = initial_current
        {
            replaced_detached_items || curr.text() != prev.text()
        } else {
            self.selected().is_some() != initial_current.is_some()
        };
        SkimRender {
            items_updated,
            run_preview,
        }
    }
}

fn toggle_item(sel: &mut IndexSet<MatchedItem>, item: MatchedItem) {
    if !sel.shift_remove(&item) && !item.disabled() {
        sel.insert(item);
    }
}

#[cfg(test)]
#[path = "item_list_tests.rs"]
mod tests;
