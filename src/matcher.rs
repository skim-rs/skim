//! This module contains the matching coordinator
use crate::thread_pool::{self, ThreadPool};
use crate::tui::item_list::{AllItems, ProcessedItems};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::engine::normalized::NormalizedEngineFactory;
use crate::engine::split::SplitMatchEngineFactory;
use crate::item::{ITEM_PAGE_SIZE, ItemPage, ItemPool, MatchEntry, RankBuilder};
use crate::prelude::{AndOrEngineFactory, ExactOrFuzzyEngineFactory, RegexEngineFactory};
use crate::{CaseMatching, MatchEngine, MatchEngineFactory, SkimOptions};

/// How a batch joins the previous results for the same query.
#[derive(Clone, Copy)]
pub(crate) enum MergeStrategy {
    Replace,
    SortedMerge,
    Append,
    Prepend,
}

type LatestMatches = Mutex<Option<(usize, Arc<Vec<MatchEntry>>)>>;

#[allow(clippy::too_many_arguments)]
fn merge_worker_results(
    worker_results: Vec<Vec<MatchEntry>>,
    all: Option<AllItems>,
    pool: Arc<ItemPool>,
    engine: Arc<dyn MatchEngine>,
    no_sort: bool,
    latest: &LatestMatches,
    processed_items: &Mutex<Option<ProcessedItems>>,
    merge_strategy: MergeStrategy,
    generation: usize,
    current_generation: &AtomicUsize,
    needs_render: &AtomicBool,
) {
    if current_generation.load(Ordering::Acquire) != generation {
        return;
    }

    let mut batch = Vec::with_capacity(worker_results.iter().map(Vec::len).sum());
    for chunk in worker_results {
        batch.extend(chunk);
    }
    if !no_sort {
        // Stable sort detects the sorted runs produced by the workers.
        batch.sort();
    }
    let base = if matches!(merge_strategy, MergeStrategy::Replace) {
        None
    } else {
        latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|(batch_generation, _)| *batch_generation == generation)
            .map(|(_, items)| Arc::clone(items))
    };
    let mut prepended = if matches!(merge_strategy, MergeStrategy::Prepend) {
        batch.len()
    } else {
        0
    };
    let items = match base {
        Some(base) if batch.is_empty() => base,
        Some(base) if !base.is_empty() => Arc::new(match merge_strategy {
            MergeStrategy::SortedMerge => MatchEntry::merge_sorted(&base, &batch),
            MergeStrategy::Append => [base.as_slice(), &batch].concat(),
            MergeStrategy::Prepend => [batch.as_slice(), &base].concat(),
            MergeStrategy::Replace => unreachable!(),
        }),
        _ => Arc::new(batch),
    };

    trace!(
        "matcher stop, total matched: {}",
        all.map_or(items.len(), |all| all.len)
    );

    // No list is built with either lock held. Validate again before publishing.
    let mut latest = latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut pending = processed_items
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if current_generation.load(Ordering::Acquire) != generation {
        return;
    }
    if !matches!(merge_strategy, MergeStrategy::Replace)
        && let Some(previous) = pending.as_ref().filter(|previous| previous.generation == generation)
    {
        prepended += previous.prepended;
    }
    let old_latest = latest.replace((generation, Arc::clone(&items)));
    let old_pending = pending.replace(ProcessedItems {
        items,
        all,
        pool,
        prepended,
        generation,
        engine,
    });
    drop(pending);
    drop(latest);
    needs_render.store(true, Ordering::Relaxed);
    drop((old_latest, old_pending));
}

//==============================================================================
/// Control handle for a running matcher operation.
///
/// Provides methods to check status, retrieve results, and stop the matcher.
pub struct MatcherControl {
    stopped: Arc<AtomicBool>,
    interrupt: Arc<AtomicBool>,
    processed: Arc<AtomicUsize>,
    matched: Arc<AtomicUsize>,
}

impl Default for MatcherControl {
    fn default() -> Self {
        Self {
            stopped: Arc::new(AtomicBool::new(true)),
            interrupt: Arc::new(AtomicBool::new(false)),
            processed: Default::default(),
            matched: Default::default(),
        }
    }
}

impl MatcherControl {
    /// Returns the number of items that have been processed so far.
    #[must_use]
    pub fn get_num_processed(&self) -> usize {
        self.processed.load(Ordering::Relaxed)
    }

    /// Returns the number of items that have matched so far.
    #[must_use]
    pub fn get_num_matched(&self) -> usize {
        self.matched.load(Ordering::Relaxed)
    }

    /// Signals the matcher to stop processing.
    pub fn kill(&mut self) {
        self.interrupt.store(true, Ordering::Relaxed);
    }

    /// Returns true if the matcher has stopped (either completed or killed).
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

impl Drop for MatcherControl {
    fn drop(&mut self) {
        self.kill();
    }
}

//==============================================================================
/// The main matcher that coordinates fuzzy/exact matching of items against a query.
pub struct Matcher {
    engine_factory: Rc<dyn MatchEngineFactory>,
    case_matching: CaseMatching,
    /// The rank builder used by the engines and to build match entry sort keys.
    pub rank_builder: Arc<RankBuilder>,
    latest: Arc<LatestMatches>,
    /// The engine factory matches every item for the empty query, with ranks
    /// that only differ by index: the list can show the pool as is.
    empty_query_matches_all: bool,
}

impl Matcher {
    /// Creates a new Matcher builder with the given engine factory.
    pub fn builder(engine_factory: Rc<dyn MatchEngineFactory>) -> Self {
        Self {
            engine_factory,
            case_matching: CaseMatching::default(),
            rank_builder: Arc::new(RankBuilder::default()),
            latest: Arc::default(),
            empty_query_matches_all: false,
        }
    }

    /// Sets the case matching mode (smart, ignore, or respect).
    #[must_use]
    pub fn case(mut self, case_matching: CaseMatching) -> Self {
        self.case_matching = case_matching;
        self
    }

    /// Sets the rank builder (carries tiebreak criteria).
    #[must_use]
    pub fn rank_builder(mut self, rank_builder: Arc<RankBuilder>) -> Self {
        self.rank_builder = rank_builder;
        self
    }

    /// Declares that the engine factory matches every item for the empty query,
    /// with ranks that only differ by index.
    #[must_use]
    pub(crate) fn empty_query_matches_all(mut self, matches_all: bool) -> Self {
        self.empty_query_matches_all = matches_all;
        self
    }

    /// Finalizes the builder and returns the configured Matcher.
    #[must_use]
    pub fn build(self) -> Self {
        self
    }

    /// Creates a `MatchEngineFactory` from the given options.
    ///
    /// This is useful when you need the factory directly (e.g., for filter mode)
    /// without creating a full Matcher instance.
    #[must_use]
    pub fn create_engine_factory(options: &SkimOptions) -> Rc<dyn MatchEngineFactory> {
        Self::create_engine_factory_with_builder(options).0
    }

    /// Creates a `MatchEngineFactory` and the associated `RankBuilder` from the given options.
    ///
    /// Use the builder to construct sorted match entries from ranks.
    #[must_use]
    pub fn create_engine_factory_with_builder(options: &SkimOptions) -> (Rc<dyn MatchEngineFactory>, Arc<RankBuilder>) {
        if options.regex {
            let rank_builder = Arc::new(RankBuilder::new(options.tiebreak.clone()).tac(options.tac));
            let regex_factory = RegexEngineFactory::builder().rank_builder(rank_builder.clone());
            let factory: Rc<dyn MatchEngineFactory> = if options.normalize {
                Rc::new(NormalizedEngineFactory::new(regex_factory))
            } else {
                Rc::new(regex_factory)
            };
            (factory, rank_builder)
        } else {
            let rank_builder = Arc::new(RankBuilder::new(options.tiebreak.clone()).tac(options.tac));
            log::debug!("Creating matcher for algo {:?}", options.algorithm);
            let fuzzy_engine_factory = ExactOrFuzzyEngineFactory::builder()
                .fuzzy_algorithm(options.algorithm)
                .exact_mode(options.exact)
                .typos(options.typos)
                .filter_mode(options.filter.is_some())
                .last_match(options.last_match)
                .rank_builder(rank_builder.clone())
                .build();

            // Parse AND (space) and OR (`|`) terms. With split_match, the query delimiter
            // splits these terms between the two parts of the items.
            let mut factory: Box<dyn MatchEngineFactory> = if let Some(delimiter) = options.split_match {
                Box::new(SplitMatchEngineFactory::new(fuzzy_engine_factory, delimiter))
            } else {
                Box::new(AndOrEngineFactory::new(fuzzy_engine_factory))
            };

            // Wrap with NormalizedEngineFactory if normalization is requested
            if options.normalize {
                factory = Box::new(NormalizedEngineFactory::new(factory));
            }

            let factory: Rc<dyn MatchEngineFactory> = Rc::new(factory);
            (factory, rank_builder)
        }
    }

    /// Creates a Matcher configured from the given `SkimOptions`.
    #[must_use]
    pub fn from_options(options: &SkimOptions) -> Self {
        let (engine_factory, rank_builder) = Self::create_engine_factory_with_builder(options);
        Matcher::builder(engine_factory)
            .case(options.case)
            .rank_builder(rank_builder)
            // Skim's factories use `MatchAllEngine` for it; the regex one does not.
            .empty_query_matches_all(!options.regex)
            .build()
    }

    /// Returns the case matching setting for this matcher.
    #[must_use]
    pub fn case_matching(&self) -> CaseMatching {
        self.case_matching
    }

    /// Returns a reference to the engine factory.
    #[must_use]
    pub fn engine_factory(&self) -> &Rc<dyn MatchEngineFactory> {
        &self.engine_factory
    }

    /// Whether the results of `query` are all the pool items in index order:
    /// `Some(descending)`, or `None` if they must be matched and sorted. Then
    /// the matcher only counts the items and the list shows the pool as is.
    fn lists_pool(&self, query: &str, no_sort: bool, tac: bool) -> Option<bool> {
        if !self.empty_query_matches_all || !query.is_empty() {
            None
        } else if no_sort {
            Some(tac)
        } else {
            self.rank_builder.empty_query_order()
        }
    }

    pub(crate) fn clear_results(&self) {
        let old = self
            .latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(old);
    }

    /// Runs the matcher on items from the pool in a background thread.
    ///
    /// When matching completes, the coordinator publishes the full result list,
    /// then signals
    /// `needs_render` so the UI picks up the new data on its next tick.
    ///
    /// Returns a `MatcherControl` that can be used to monitor progress or
    /// stop the matcher.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub(crate) fn run(
        &self,
        query: &str,
        item_pool: &Arc<ItemPool>,
        thread_pool: &Arc<ThreadPool>,
        processed_items: Arc<Mutex<Option<ProcessedItems>>>,
        merge_strategy: MergeStrategy,
        no_sort: bool,
        tac: bool,
        generation: usize,
        current_generation: Arc<AtomicUsize>,
        needs_render: Arc<AtomicBool>,
    ) -> MatcherControl {
        let matcher_engine = self.engine_factory.create_engine_with_case(query, self.case_matching);
        debug!("engine: {matcher_engine}");
        if matches!(merge_strategy, MergeStrategy::Replace) {
            self.clear_results();
        }
        if let Some(descending) = self.lists_pool(query, no_sort, tac) {
            let indices = item_pool.take_indices();
            merge_worker_results(
                Vec::new(),
                Some(AllItems {
                    len: indices.end,
                    descending,
                }),
                Arc::clone(item_pool),
                Arc::from(matcher_engine),
                no_sort,
                &self.latest,
                &processed_items,
                merge_strategy,
                generation,
                &current_generation,
                &needs_render,
            );
            let control = MatcherControl::default();
            control.matched.store(indices.len(), Ordering::Relaxed);
            control.processed.store(indices.len(), Ordering::Relaxed);
            return control;
        }

        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_clone = stopped.clone();
        let interrupt = Arc::new(AtomicBool::new(false));
        let interrupt_clone = interrupt.clone();
        let processed = Arc::new(AtomicUsize::new(0));
        let processed_clone = processed.clone();
        let matched = Arc::new(AtomicUsize::new(0));
        let matched_clone = matched.clone();
        let rank_builder = self.rank_builder.clone();
        let latest = Arc::clone(&self.latest);

        // Capture the pages and their indices before another restart can reset the pool.
        let (indices, mut pages) = item_pool.take_pages();
        trace!("matcher start, total: {}", indices.len());
        let reverse = tac && no_sort;
        if reverse {
            pages.reverse();
        }
        let page_count = pages.len();

        let pool = Arc::clone(item_pool);

        // The coordinator runs on a dedicated OS thread so it does not occupy
        // a pool slot while waiting for workers.  All pool threads are
        // therefore available for the parallel matching work.
        let num_workers = thread_pool.num_threads().min(page_count);
        let pool_for_work = Arc::clone(thread_pool);

        std::thread::spawn(move || {
            // Clones for the process_chunk closure.
            let matcher_engine: Arc<dyn MatchEngine> = Arc::from(matcher_engine);
            let engine_for_merge = Arc::clone(&matcher_engine);
            let interrupt_for_work = Arc::clone(&interrupt);
            let interrupt_for_sort = Arc::clone(&interrupt);
            let processed_for_work = Arc::clone(&processed);
            let matched_for_work = Arc::clone(&matched);

            thread_pool::parallel_work_queue(
                &pool_for_work,
                num_workers,
                &Arc::new(pages),
                1,
                no_sort,
                // identity – seed value for each worker's local accumulator
                Vec::<MatchEntry>::new,
                // process_chunk – called for each chunk; returns a Vec of matches
                move |job, pages: &[Arc<ItemPage>]| {
                    let page = if reverse { page_count - 1 - job } else { job };
                    let page_start = (indices.start / ITEM_PAGE_SIZE + page) * ITEM_PAGE_SIZE;
                    let start = indices.start.max(page_start);
                    let items = &pages[0][start - page_start..];
                    let mut local_matches = Vec::new();
                    let mut processed = 0usize;
                    let rank_item = |(i, item): (usize, &Arc<dyn crate::SkimItem>)| {
                        if processed.is_multiple_of(64) && interrupt_for_work.load(Ordering::Relaxed) {
                            return None;
                        }
                        processed += 1;
                        // Only rank here; the UI computes highlights for the displayed items.
                        if let Some(mut rank) = matcher_engine.match_rank(item.as_ref()) {
                            rank.index = i32::try_from(start + i).expect("input index fits in i32");
                            local_matches.push(MatchEntry::new(&rank, &rank_builder));
                        }
                        Some(())
                    };
                    let mut indexed = items.iter().enumerate();
                    let _ = if reverse {
                        indexed.rev().try_for_each(rank_item)
                    } else {
                        indexed.try_for_each(rank_item)
                    };

                    // Flush counters for this chunk so the UI sees progress.
                    processed_for_work.fetch_add(processed, Ordering::Relaxed);
                    if !local_matches.is_empty() {
                        matched_for_work.fetch_add(local_matches.len(), Ordering::Relaxed);
                    }

                    local_matches
                },
                // reduce – accumulate chunk matches into the worker-local Vec.
                // No sorting here — that would be O(m²/chunk_size) per worker.
                |acc: &mut Vec<MatchEntry>, mut partial: Vec<MatchEntry>| {
                    if acc.len() >= partial.len() {
                        acc.extend(partial);
                    } else {
                        partial.append(acc);
                        *acc = partial;
                    }
                },
                // prepare – sort each worker's accumulator **on the worker
                // thread** so that sorting runs in parallel across all workers.
                // A single O((m/k)·log(m/k)) sort per worker is far cheaper
                // than sorting during reduce.
                // sort_unstable is used here because the worker's accumulator
                // has no pre-existing sorted runs (items were appended in
                // chunk order), so driftsort's run-detection overhead is pure
                // cost.  The final merge uses sort() so that driftsort can
                // exploit the k sorted runs produced by the workers.
                move |acc: &mut Vec<MatchEntry>| {
                    if !interrupt_for_sort.load(Ordering::Relaxed) {
                        acc.sort_unstable();
                    }
                },
                |worker_results: Vec<Vec<MatchEntry>>| {
                    if interrupt.load(Ordering::SeqCst) {
                        return;
                    }

                    merge_worker_results(
                        worker_results,
                        None,
                        pool,
                        engine_for_merge,
                        no_sort,
                        &latest,
                        &processed_items,
                        merge_strategy,
                        generation,
                        &current_generation,
                        &needs_render,
                    );
                },
            );
            // A caller that sees a stopped matcher must also see its final counts.
            stopped.store(true, Ordering::Release);
        });

        MatcherControl {
            stopped: stopped_clone,
            interrupt: interrupt_clone,
            matched: matched_clone,
            processed: processed_clone,
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage, coverage(off))]
mod tests {
    use super::*;
    use crate::Rank;
    use crate::item::RankBuilder;
    use crate::options::SkimOptionsBuilder;

    #[test]
    fn from_options_exposes_case_and_factory() {
        let options = SkimOptionsBuilder::default()
            .case(CaseMatching::Ignore)
            .build()
            .unwrap();
        let matcher = Matcher::from_options(&options);
        assert_eq!(matcher.case_matching(), CaseMatching::Ignore);
        // The factory builds a working engine.
        let engine = matcher.engine_factory().create_engine("foo");
        assert!(engine.match_item(&"foobar".to_string()).is_some());
    }

    #[test]
    fn create_engine_factory_builds_fuzzy_engine() {
        let options = SkimOptions::default();
        let factory = Matcher::create_engine_factory(&options);
        let engine = factory.create_engine("fb");
        assert!(engine.match_item(&"foobar".to_string()).is_some());
    }

    #[test]
    fn create_engine_factory_regex_with_normalize() {
        let options = SkimOptionsBuilder::default()
            .regex(true)
            .normalize(true)
            .build()
            .unwrap();
        let (factory, _rank) = Matcher::create_engine_factory_with_builder(&options);
        let engine = factory.create_engine("ba.");
        assert!(engine.match_item(&"foobar".to_string()).is_some());
    }

    #[test]
    fn exact_and_regex_rank_without_highlights() {
        for (regex, exact, queries) in [(true, false, ["é+", "[", "^"]), (false, true, ["é", "!é", "^é$"])] {
            let options = SkimOptionsBuilder::default().regex(regex).exact(exact).build().unwrap();
            let factory = Matcher::create_engine_factory(&options);
            for query in queries {
                let engine = factory.create_engine(query);
                for text in ["héé", "é", "foo", ""] {
                    let item = text.to_owned();
                    assert_eq!(
                        engine.match_rank(&item),
                        engine.match_item(&item).map(|result| result.rank)
                    );
                }
            }
        }
    }

    #[test]
    fn regex_factory_uses_configured_tiebreak() {
        let options = SkimOptionsBuilder::default()
            .regex(true)
            .tiebreak(vec![crate::RankCriteria::Length])
            .build()
            .unwrap();
        let (factory, rank_builder) = Matcher::create_engine_factory_with_builder(&options);
        let engine = factory.create_engine("a");
        let input = ["aaaa", "a", "aaa"];
        let mut matches: Vec<_> = input
            .into_iter()
            .enumerate()
            .map(|(index, text)| {
                let mut rank = engine.match_rank(&text.to_string()).unwrap();
                rank.index = i32::try_from(index).unwrap();
                MatchEntry::new(&rank, &rank_builder)
            })
            .collect();
        matches.sort();

        let output: Vec<_> = matches.iter().map(|item| input[item.index as usize]).collect();
        assert_eq!(output, ["a", "aaa", "aaaa"]);
    }

    fn entry(index: i32) -> MatchEntry {
        MatchEntry::new(
            &Rank {
                index,
                ..Rank::default()
            },
            &RankBuilder::default(),
        )
    }

    #[test]
    fn stale_generation_cannot_publish_results() {
        let processed = Mutex::new(None);
        let latest = LatestMatches::default();
        let needs_render = AtomicBool::new(false);
        merge_worker_results(
            vec![vec![entry(0)]],
            None,
            Arc::default(),
            Arc::new(crate::engine::all::MatchAllEngine::builder().build()),
            false,
            &latest,
            &processed,
            MergeStrategy::Replace,
            1,
            &AtomicUsize::new(2),
            &needs_render,
        );
        assert!(processed.lock().unwrap().is_none());
        assert!(latest.lock().unwrap().is_none());
        assert!(!needs_render.load(Ordering::Relaxed));
    }

    #[test]
    fn replace_ignores_latest_of_old_generation() {
        for strategy in [MergeStrategy::Replace, MergeStrategy::SortedMerge] {
            let old = Arc::new(vec![entry(0)]);
            let pool = Arc::new(ItemPool::default());
            let engine = Arc::new(crate::engine::all::MatchAllEngine::builder().build());
            let processed = Mutex::new(Some(ProcessedItems {
                items: Arc::clone(&old),
                prepended: 3,
                generation: 0,
                all: None,
                pool: Arc::clone(&pool),
                engine: engine.clone(),
            }));
            let latest = LatestMatches::new(Some((0, old)));
            let needs_render = AtomicBool::new(false);
            merge_worker_results(
                vec![vec![entry(2)], vec![entry(1)]],
                None,
                pool,
                engine,
                false,
                &latest,
                &processed,
                strategy,
                1,
                &AtomicUsize::new(1),
                &needs_render,
            );
            let result = processed.into_inner().unwrap().unwrap();
            assert_eq!(result.generation, 1);
            assert_eq!(result.prepended, 0);
            assert_eq!(*result.items, [entry(1), entry(2)]);
            assert!(Arc::ptr_eq(&result.items, &latest.into_inner().unwrap().unwrap().1));
            assert!(needs_render.load(Ordering::Relaxed));
        }
    }

    #[test]
    fn cancelled_matcher_stops_inside_a_page_without_publishing() {
        use crate::SkimItem;
        use crate::theme::ColorTheme;
        use crate::tui::App;
        use std::borrow::Cow;
        use std::time::{Duration, Instant};

        struct BlockingItem {
            began: kanal::Sender<()>,
            resume: kanal::Receiver<()>,
        }
        impl SkimItem for BlockingItem {
            fn text(&self) -> Cow<'_, str> {
                self.began.send(()).unwrap();
                self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
                Cow::Borrowed("ax")
            }
        }

        let (began, wait_began) = kanal::bounded(1);
        let (resume, wait_resume) = kanal::bounded(1);
        let options = SkimOptionsBuilder::default().query("x").build().unwrap();
        let mut app = App::from_options(options, Arc::new(ColorTheme::default()), String::new());
        let item: Arc<dyn SkimItem> = Arc::new("ax".to_owned());
        let mut items = vec![item; ITEM_PAGE_SIZE];
        items[0] = Arc::new(BlockingItem {
            began,
            resume: wait_resume,
        });
        app.item_pool.append(items);
        app.restart_matcher(true);
        wait_began.recv_timeout(Duration::from_secs(5)).unwrap();
        app.matcher_control.kill();
        resume.send(()).unwrap();
        let start = Instant::now();
        while !app.matcher_control.stopped() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert_eq!(app.matcher_control.get_num_processed(), 64);
        assert!(app.item_list.take_processed().is_none());
    }

    #[test]
    fn empty_query_publishes_without_a_worker_run() {
        use crate::theme::ColorTheme;
        use crate::tui::App;

        let options = SkimOptionsBuilder::default().no_sort(true).tac(true).build().unwrap();
        let mut app = App::from_options(options, Arc::new(ColorTheme::default()), String::new());
        for (i, text) in ["first", "second"].into_iter().enumerate() {
            app.item_pool.append(vec![Arc::new(text.to_owned())]);
            app.restart_matcher(i == 0);
            assert!(app.matcher_control.stopped());
            assert_eq!(app.matcher_control.get_num_processed(), 1);
            assert_eq!(app.matcher_control.get_num_matched(), 1);
            assert_eq!(app.item_pool.num_not_taken(), 0);
            let processed = app.item_list.take_processed().unwrap();
            assert!(processed.items.is_empty());
            assert_eq!(processed.all.unwrap().len, i + 1);
            app.item_list.apply_processed(processed);
            assert_eq!(app.item_list.get(0).unwrap().text(), text);
        }
    }

    #[test]
    fn incremental_runs_publish_full_lists_equal_to_one_full_run() {
        use crate::theme::ColorTheme;
        use crate::tui::App;
        use crate::tui::widget::SkimWidget;
        use ratatui::buffer::Buffer;
        use ratatui::layout::Rect;
        use std::time::{Duration, Instant};

        use crate::SkimItem;

        let mut first = vec!["skip"; ITEM_PAGE_SIZE - 3];
        first.extend(["ba", "a"]);
        let batches = [first.as_slice(), &["ab", "cdaef", "no"], &["abc", "xyza", "a"]];
        let run = |app: &mut App, force| {
            app.restart_matcher(force);
            let start = Instant::now();
            while !app.matcher_control.stopped() {
                assert!(start.elapsed() < Duration::from_secs(5), "matcher did not stop");
                std::thread::yield_now();
            }
        };
        let append = |app: &App, batch: &[&str]| {
            app.item_pool.append(
                batch
                    .iter()
                    .map(|&text| Arc::new(text.to_owned()) as Arc<dyn SkimItem>)
                    .collect(),
            )
        };
        let area = Rect::new(0, 0, 20, 5);
        for (no_sort, tac) in [(false, false), (true, false), (false, true), (true, true)] {
            for render_each_batch in [false, true] {
                let app = || {
                    let options = SkimOptionsBuilder::default()
                        .no_sort(no_sort)
                        .tac(tac)
                        .query("a")
                        .build()
                        .unwrap();
                    App::from_options(options, Arc::new(ColorTheme::default()), String::new())
                };
                let mut incremental = app();
                let mut full = app();
                let mut prepended = 0;
                for (i, batch) in batches.iter().enumerate() {
                    append(&incremental, batch);
                    append(&full, batch);
                    run(&mut incremental, i == 0);
                    run(&mut full, true);
                    let expected = full.item_list.take_processed().unwrap();
                    let pending = incremental.item_list.processed_items.lock().unwrap();
                    let actual = pending.as_ref().unwrap();
                    assert_eq!(actual.items, expected.items, "no_sort={no_sort}, tac={tac}, batch={i}");
                    if no_sort && tac {
                        if i > 0 {
                            prepended += incremental.matcher_control.get_num_matched();
                        }
                        assert_eq!(actual.prepended, prepended);
                    }
                    drop(pending);
                    if render_each_batch || i == batches.len() - 1 {
                        prepended = 0;
                        incremental.item_list.render(area, &mut Buffer::empty(area));
                        full.item_list.apply_processed(expected);
                        let texts = |app: &App| {
                            app.item_list
                                .resolve_all()
                                .into_iter()
                                .map(|item| item.text().into_owned())
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(texts(&incremental), texts(&full));
                    }
                }
            }
        }
    }

    /// The wrapping engines rank every item with `match_rank`: it must equal `match_item`.
    #[test]
    fn wrapper_engines_match_rank_equals_match_item_rank() {
        let options = SkimOptionsBuilder::default()
            .split_match(':')
            .normalize(true)
            .tiebreak(vec![crate::RankCriteria::Begin, crate::RankCriteria::End])
            .build()
            .unwrap();
        let factory = Matcher::create_engine_factory(&options);
        for query in ["ab", "ab:cd", "é:f", "a | x", "ab cd"] {
            let engine = factory.create_engine(query);
            for text in ["xab:cd", "café:fé", "abc", "zz:ab", "a:b:c", "Ébc:dfx"] {
                let text = text.to_string();
                assert_eq!(
                    engine.match_rank(&text),
                    engine.match_item(&text).map(|result| result.rank),
                    "{query:?} {text:?}"
                );
            }
        }
    }
}
