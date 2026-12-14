use std::cmp::Reverse;

use super::MergeStrategy;
use crate::Rank;
use crate::item::{MatchEntry, RankBuilder, RankCriteria, merge_sorted};

/// The layout is fixed for a query. Keep only the keys needed to merge later batches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MatchList {
    /// Descending score, begin, end, and signed input index (negative for --tac).
    Ranked(Vec<(Reverse<i32>, i32, i32, i32)>),
    /// Input index and score. No sort keys are needed for --no-sort.
    Input(Vec<(u32, i32)>),
    Custom(Vec<MatchEntry>),
}

impl Default for MatchList {
    fn default() -> Self {
        Self::Custom(Vec::new())
    }
}

impl MatchList {
    pub(super) fn new(builder: &RankBuilder, no_sort: bool) -> Self {
        if no_sort {
            Self::Input(Vec::new())
        } else if builder.criteria() == [RankCriteria::Score, RankCriteria::Begin, RankCriteria::End] {
            Self::Ranked(Vec::new())
        } else {
            Self::default()
        }
    }

    pub(super) fn push(&mut self, rank: &Rank, builder: &RankBuilder) {
        match self {
            Self::Ranked(rows) => {
                rows.push((Reverse(rank.score), rank.begin, rank.end, builder.index_key(rank.index)));
            }
            Self::Input(rows) => rows.push((rank.index.unsigned_abs(), rank.score)),
            Self::Custom(rows) => rows.push(MatchEntry::new(rank, builder)),
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Ranked(rows) => rows.len(),
            Self::Input(rows) => rows.len(),
            Self::Custom(rows) => rows.len(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn get(&self, position: usize) -> Option<(usize, i32)> {
        match self {
            Self::Ranked(rows) => {
                let &(Reverse(score), _, _, index) = rows.get(position)?;
                Some((index.unsigned_abs() as usize, score))
            }
            Self::Input(rows) => rows.get(position).map(|&(index, score)| (index as usize, score)),
            Self::Custom(rows) => rows.get(position).map(|row| (row.index as usize, row.score)),
        }
    }

    // Manual additions only affect the display, never the matcher's sorted list.
    pub(crate) fn append(&mut self, items: &mut Vec<MatchEntry>) {
        match self {
            Self::Ranked(rows) => rows.extend(
                items
                    .drain(..)
                    .map(|item| (Reverse(item.score), 0, 0, i32::try_from(item.index).unwrap_or(i32::MAX))),
            ),
            Self::Input(rows) => rows.extend(items.drain(..).map(|item| (item.index, item.score))),
            Self::Custom(rows) => rows.append(items),
        }
    }

    pub(super) fn extend(&mut self, other: Self) {
        if self.is_empty() {
            *self = other;
            return;
        }
        match (self, other) {
            (Self::Ranked(a), Self::Ranked(b)) => a.extend(b),
            (Self::Input(a), Self::Input(b)) => a.extend(b),
            (Self::Custom(a), Self::Custom(b)) => a.extend(b),
            _ => unreachable!("worker layouts must agree"),
        }
    }

    pub(super) fn sort_unstable(&mut self) {
        match self {
            Self::Ranked(rows) => rows.sort_unstable(),
            Self::Custom(rows) => rows.sort_unstable(),
            Self::Input(_) => {}
        }
    }

    pub(super) fn from_workers(workers: Vec<Self>) -> Self {
        let len: usize = workers.iter().map(Self::len).sum();
        let mut workers = workers.into_iter().filter(|w| !w.is_empty());
        let Some(mut batch) = workers.next() else {
            return Self::default();
        };
        let additional = len - batch.len();
        match &mut batch {
            Self::Ranked(rows) => rows.reserve_exact(additional),
            Self::Input(rows) => rows.reserve_exact(additional),
            Self::Custom(rows) => rows.reserve_exact(additional),
        }
        for chunk in workers {
            batch.extend(chunk);
        }
        // Stable sort exploits the sorted runs produced by the workers.
        match &mut batch {
            Self::Ranked(rows) => rows.sort(),
            Self::Custom(rows) => rows.sort(),
            Self::Input(_) => {}
        }
        batch
    }

    pub(super) fn merge(&self, incoming: &Self, strategy: MergeStrategy) -> Self {
        match (self, incoming, strategy) {
            (Self::Ranked(a), Self::Ranked(b), MergeStrategy::SortedMerge) => Self::Ranked(merge_sorted(a, b)),
            (Self::Custom(a), Self::Custom(b), MergeStrategy::SortedMerge) => Self::Custom(merge_sorted(a, b)),
            (Self::Input(a), Self::Input(b), MergeStrategy::Append) => Self::Input([a.as_slice(), b].concat()),
            (Self::Input(a), Self::Input(b), MergeStrategy::Prepend) => Self::Input([b.as_slice(), a].concat()),
            _ => unreachable!("incremental results must use the same ordering"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_results_keep_scores_and_default_tiebreaks() {
        for tac in [false, true] {
            let builder = RankBuilder::default().tac(tac);
            let mut ranked = MatchList::new(&builder, false);
            let mut input = MatchList::new(&builder, true);
            let mut full = Vec::new();
            for (index, score, begin, end) in [(0, 3, 1, 2), (1, -2, 0, 1), (2, 3, 1, 2), (3, 3, 1, 3), (4, 3, 0, 5)] {
                let rank = Rank {
                    score,
                    begin,
                    end,
                    index,
                    ..Rank::default()
                };
                ranked.push(&rank, &builder);
                input.push(&rank, &builder);
                full.push(MatchEntry::new(&rank, &builder));
                assert_eq!(input.get(full.len() - 1), Some((full.len() - 1, score)));
            }
            ranked.sort_unstable();
            full.sort_unstable();
            for (position, row) in full.iter().enumerate() {
                assert_eq!(ranked.get(position), Some((row.index as usize, row.score)));
            }
        }
    }
}
