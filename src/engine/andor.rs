use std::fmt::{Display, Error, Formatter};

use crate::{MatchEngine, MatchResult, Rank, SkimItem};

//------------------------------------------------------------------------------
// OrEngine, a combinator
pub struct OrEngine {
    engines: Vec<Box<dyn MatchEngine>>,
}

impl OrEngine {
    pub fn builder() -> Self {
        Self { engines: vec![] }
    }

    pub fn engines(mut self, mut engines: Vec<Box<dyn MatchEngine>>) -> Self {
        self.engines.append(&mut engines);
        self
    }

    pub fn build(self) -> Self {
        self
    }
}

impl MatchEngine for OrEngine {
    fn match_item(&self, item: &dyn SkimItem) -> Option<MatchResult> {
        let result = self
            .engines
            .iter()
            .map(|e| e.match_item(item))
            .max_by_key(|res| res.as_ref().map(|matched| matched.rank.score));

        result?
    }

    fn match_rank(&self, item: &dyn SkimItem) -> Option<Rank> {
        self.engines
            .iter()
            .filter_map(|e| e.match_rank(item))
            .max_by_key(|rank| rank.score)
    }
}

impl Display for OrEngine {
    fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
        write!(
            f,
            "(Or: {})",
            self.engines
                .iter()
                .map(|e| format!("{e}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

//------------------------------------------------------------------------------
// AndEngine, a combinator
pub struct AndEngine {
    engines: Vec<Box<dyn MatchEngine>>,
}

impl AndEngine {
    pub fn builder() -> Self {
        Self { engines: vec![] }
    }

    pub fn engines(mut self, mut engines: Vec<Box<dyn MatchEngine>>) -> Self {
        self.engines.append(&mut engines);
        self
    }

    pub fn build(self) -> Self {
        self
    }

    /// Sums the scores and takes the widest span.
    ///
    /// A term without a matched range (inverse or empty) has no position: its `0..0` must not
    /// move the span, or the position tiebreaks see every item as matching at 0.
    fn merge_ranks(acc: Rank, rank: Rank) -> Rank {
        let (begin, end) = if rank.begin == rank.end {
            (acc.begin, acc.end)
        } else if acc.begin == acc.end {
            (rank.begin, rank.end)
        } else {
            (acc.begin.min(rank.begin), acc.end.max(rank.end))
        };
        Rank {
            score: acc.score.saturating_add(rank.score),
            begin,
            end,
            ..acc
        }
    }

    /// Merges the ranks of the terms, and tags the highlight of the i-th term with group `i`.
    fn merge_matched_items(items: Vec<MatchResult>) -> MatchResult {
        let first = items[0].rank;
        let rank = items[1..]
            .iter()
            .fold(first, |acc, item| Self::merge_ranks(acc, item.rank));
        let matched_range = items.into_iter().map(|item| item.matched_range).collect();
        MatchResult { rank, matched_range }
    }
}

impl MatchEngine for AndEngine {
    fn match_item(&self, item: &dyn SkimItem) -> Option<MatchResult> {
        // Fast path: single sub-engine — skip merge entirely.
        if self.engines.len() == 1 {
            return self.engines[0].match_item(item);
        }

        let mut results = vec![];
        for engine in &self.engines {
            let result = engine.match_item(item)?;
            results.push(result);
        }

        if results.is_empty() {
            None
        } else {
            Some(Self::merge_matched_items(results))
        }
    }

    /// Same rank as `merge_matched_items`, without the matched ranges.
    fn match_rank(&self, item: &dyn SkimItem) -> Option<Rank> {
        let mut ranks = self.engines.iter().map(|e| e.match_rank(item));
        let first = ranks.next()??;
        ranks.try_fold(first, |acc, rank| Some(Self::merge_ranks(acc, rank?)))
    }
}

impl Display for AndEngine {
    fn fmt(&self, f: &mut Formatter) -> Result<(), Error> {
        write!(
            f,
            "(And: {})",
            self.engines
                .iter()
                .map(|e| format!("{e}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

#[cfg(test)]
#[path = "andor_tests.rs"]
mod tests;
