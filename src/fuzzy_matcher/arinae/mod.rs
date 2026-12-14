//! Arinae fuzzy matching algorithm.
//!
//! Uses a Smith-Waterman local alignment approach with affine gap penalties
//! and context-sensitive bonuses.
//!
//! ## Key design choices
//!
//! - **Single score per cell** (u16 saturating) plus a 2-bit direction tag
//!   for traceback. Gap open vs extend is tracked via the direction tag.
//! - **Semi-global alignment**: the pattern must be fully consumed, but
//!   alignment can start/end at any position in the choice string.
//!
//!
//! ## Pruning strategies
//!
//! - **Row-range banding**: each DP cell is only computed when the row/column
//!   pair falls within the feasible alignment band. In exact mode the band is
//!   derived from precomputed first/last match columns for each pattern
//!   character; in typo mode a diagonal ± bandwidth envelope is used.
//! - **Interpair max-score pruning**: after processing a column (score-only)
//!   or row (full DP), if all cells are zero for several consecutive
//!   iterations, the alignment is dead and we terminate early.

#![allow(clippy::inline_always)]

mod algo;
mod atom;
mod banding;
mod constants;
mod helpers;
mod matrix;
mod prefilter;
#[cfg(test)]
mod tests;
mod wavefront;

use std::cell::RefCell;

use thread_local::ThreadLocal;

use self::algo::{full_dp, range_dp};
use self::atom::Atom;
use self::banding::{BandingInfo, compute_banding};
use self::constants::{CAMEL_CASE_BONUS, MATCH_BONUS, START_OF_STRING_BONUS};
use self::prefilter::cheap_typo_prefilter;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
use self::wavefront::{WaveBufs, wavefront_range_dp};

use self::matrix::{CELL_ZERO, Cell, Dir, RankRows, SWMatrix};
use crate::CaseMatching;
use crate::fuzzy_matcher::{FuzzyMatcher, MatchIndices, ScoreType};

type Score = i16;

fn positional_bonus<C: Atom>(prev: C, cur: C) -> Score {
    prev.separator_bonus() + CAMEL_CASE_BONUS * Score::from(prev.is_lowercase() && !cur.is_lowercase())
}

fn precompute_bonuses<C: Atom>(cho: &[C], buf: &mut Vec<Score>) {
    // Reset length (O(1), no deallocation) then fill with fresh values.
    buf.clear();
    // The first character always gets START_OF_STRING_BONUS.
    // Subsequent characters get a bonus based on the previous character:
    //   - separator_bonus() when the previous char is a separator (the exact
    //     bonus depends on the separator — see SEPARATOR_TABLE in constants.rs),
    //   - CAMEL_CASE_BONUS when transitioning from lowercase to non-lowercase.
    // Using a safe iterator lets the compiler auto-vectorise the loop.
    let bonus_iter = std::iter::once(START_OF_STRING_BONUS).chain(cho.windows(2).map(|w| positional_bonus(w[0], w[1])));
    buf.extend(bonus_iter);
}

/// Arinae fuzzy matcher: Smith-Waterman local alignment with affine gap
/// penalties and context-sensitive bonuses.
#[derive(Debug, Default)]
pub struct ArinaeMatcher {
    pub(crate) case: CaseMatching,
    pub(crate) allow_typos: bool,
    pub(crate) use_last_match: bool,

    full_buf: ThreadLocal<RefCell<SWMatrix>>,
    rank_buf: ThreadLocal<RefCell<RankRows>>,
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    wave_buf: ThreadLocal<RefCell<WaveBufs>>,
    indices_buf: ThreadLocal<RefCell<MatchIndices>>,
    #[allow(clippy::type_complexity)]
    char_buf: ThreadLocal<RefCell<(Vec<char>, Vec<char>)>>,
    bonus_buf: ThreadLocal<RefCell<Vec<Score>>>,
}

impl ArinaeMatcher {
    /// Create a new `ArinaeMatcher` with the given settings.
    #[must_use]
    pub fn new(case: CaseMatching, allow_typos: bool, use_last_match: bool) -> Self {
        Self {
            case,
            allow_typos,
            use_last_match,
            ..Default::default()
        }
    }

    #[inline(always)]
    fn respect_case<C: Atom>(&self, pattern: &[C]) -> bool {
        self.case == CaseMatching::Respect
            || (self.case == CaseMatching::Smart && pattern.iter().any(|&b| Into::<char>::into(b).is_uppercase()))
    }

    /// Dispatch to `full_dp` with the appropriate const generics.
    /// Assumes prefilters, banding, and bonuses have already been computed.
    fn dispatch_dp<C: Atom>(
        &self,
        cho: &[C],
        pat: &[C],
        bonuses: &[Score],
        respect_case: bool,
        compute_indices: bool,
        banding: &BandingInfo,
    ) -> Option<(ScoreType, MatchIndices)> {
        #[rustfmt::skip]
        let res = match (self.allow_typos, compute_indices) {
            (true, true)   => full_dp::<true , true , _>(cho, pat, bonuses, respect_case, &self.full_buf, &self.indices_buf, self.use_last_match, banding),
            (true, false)  => full_dp::<true , false, _>(cho, pat, bonuses, respect_case, &self.full_buf, &self.indices_buf, self.use_last_match, banding),
            (false, true)  => full_dp::<false, true , _>(cho, pat, bonuses, respect_case, &self.full_buf, &self.indices_buf, self.use_last_match, banding),
            (false, false) => full_dp::<false, false, _>(cho, pat, bonuses, respect_case, &self.full_buf, &self.indices_buf, self.use_last_match, banding),
        };
        res.map(|(s, idx)| (ScoreType::from(s), idx))
    }

    /// Generic helper: run full DP over slices of Atom.
    /// If `compute_indices` is true, returns the matched indices; otherwise
    /// returns a single-element vec containing the 1-indexed end column.
    fn match_slices<C: Atom>(&self, cho: &[C], pat: &[C], compute_indices: bool) -> Option<(ScoreType, MatchIndices)> {
        if pat.is_empty() {
            return Some((0, MatchIndices::new()));
        }
        if cho.is_empty() {
            return None;
        }

        let respect_case = self.respect_case(pat);

        // Prefilter for typo mode.
        if self.allow_typos && !cheap_typo_prefilter(pat, cho, respect_case) {
            return None;
        }

        // Compute banding BEFORE bonuses: the banding check (subsequence scan) is
        // a fast SIMD operation that rejects ~70% of items early.  For those items
        // we never allocate or fill the bonus buffer, saving an O(m) write pass.
        let banding = if self.allow_typos {
            compute_banding::<true, C>(pat, cho, respect_case)?
        } else {
            compute_banding::<false, C>(pat, cho, respect_case)?
        };

        // Only compute bonuses for items that survive the banding check.
        let mut bonus_buf = self.bonus_buf.get_or(|| RefCell::new(Vec::new())).borrow_mut();
        precompute_bonuses(cho, &mut bonus_buf);

        self.dispatch_dp(cho, pat, &bonus_buf, respect_case, compute_indices, &banding)
    }

    fn run(&self, choice: &str, pattern: &str, compute_indices: bool) -> Option<(ScoreType, MatchIndices)> {
        if pattern.is_empty() {
            return Some((0, MatchIndices::new()));
        }
        if choice.is_empty() {
            return None;
        }

        // Fast path for ASCII matching
        if choice.is_ascii() && pattern.is_ascii() {
            let cho = choice.as_bytes();
            let pat = pattern.as_bytes();
            return self.match_slices(cho, pat, compute_indices);
        }

        let mut bufs = self
            .char_buf
            .get_or(|| RefCell::new((Vec::new(), Vec::new())))
            .borrow_mut();
        let (ref mut pat_buf, ref mut cho_buf) = *bufs;
        pat_buf.clear();
        pat_buf.extend(pattern.chars());
        cho_buf.clear();
        cho_buf.extend(choice.chars());

        let respect_case = self.respect_case(pat_buf);

        // Prefilter for typo mode only.
        if self.allow_typos && !cheap_typo_prefilter(pat_buf, cho_buf, respect_case) {
            return None;
        }

        // Compute banding before bonuses — rejects non-matches without allocating.
        let banding = if self.allow_typos {
            compute_banding::<true, char>(pat_buf, cho_buf, respect_case)?
        } else {
            compute_banding::<false, char>(pat_buf, cho_buf, respect_case)?
        };

        let mut bonus_buf = self.bonus_buf.get_or(|| RefCell::new(Vec::new())).borrow_mut();
        precompute_bonuses(cho_buf, &mut bonus_buf);

        // Call dispatch_dp directly to avoid double-borrowing bonus_buf.
        self.dispatch_dp(cho_buf, pat_buf, &bonus_buf, respect_case, compute_indices, &banding)
    }

    fn single_ascii_range(&self, choice: &[u8], needle: u8, respect_case: bool) -> Option<(ScoreType, usize, usize)> {
        // The first DP row has no diagonal predecessor, so only the positional bonus can improve the score.
        let mut best = 0;
        let mut pos = 0;
        for (i, &c) in choice.iter().enumerate() {
            if Atom::eq(needle, c, respect_case) {
                let bonus = if i == 0 {
                    START_OF_STRING_BONUS
                } else {
                    positional_bonus(choice[i - 1], c)
                };
                let score = MATCH_BONUS + 2 * bonus;
                if score > best || (self.use_last_match && score == best) {
                    (best, pos) = (score, i);
                }
            }
        }
        (best > 0).then_some((ScoreType::from(best), pos, pos))
    }

    /// Run the DP and return `(score, begin, end)` without collecting all indices.
    ///
    /// Same result as `fuzzy_indices` + first/last index, but faster: the SIMD
    /// `wavefront_range_dp` (`x86_64` and `aarch64`, patterns of up to 8 ASCII chars) or the
    /// rolling `range_dp`. No full score matrix, no index list.
    fn run_range(&self, choice: &str, pattern: &str) -> Option<(ScoreType, usize, usize)> {
        if pattern.is_empty() {
            return Some((0, 0, 0));
        }
        if choice.is_empty() {
            return None;
        }

        let range = if choice.is_ascii() && pattern.is_ascii() {
            let cho = choice.as_bytes();
            let pat = pattern.as_bytes();
            let respect_case = self.respect_case(pat);
            if self.allow_typos && !cheap_typo_prefilter(pat, cho, respect_case) {
                return None;
            }
            // Compute banding before bonuses — rejects non-matches without allocating.
            let banding = if self.allow_typos {
                compute_banding::<true, u8>(pat, cho, respect_case)?
            } else {
                compute_banding::<false, u8>(pat, cho, respect_case)?
            };
            let mut bonus_buf = self.bonus_buf.get_or(|| RefCell::new(Vec::new())).borrow_mut();
            precompute_bonuses(cho, &mut bonus_buf);
            // Short patterns (the common case): one SIMD lane per pattern char.
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            if pat.len() <= wavefront::LANES {
                let (bonuses, last, wave) = (&bonus_buf[..], self.use_last_match, &self.wave_buf);
                let result = if self.allow_typos {
                    wavefront_range_dp::<true>(cho, pat, bonuses, respect_case, wave, last, &banding)
                } else {
                    wavefront_range_dp::<false>(cho, pat, bonuses, respect_case, wave, last, &banding)
                };
                if let Ok(range) = result {
                    return range.map(|(s, b, e)| (ScoreType::from(s), b, e));
                }
            }
            if self.allow_typos {
                range_dp::<true, _>(
                    cho,
                    pat,
                    &bonus_buf,
                    respect_case,
                    &self.rank_buf,
                    self.use_last_match,
                    &banding,
                )
            } else {
                range_dp::<false, _>(
                    cho,
                    pat,
                    &bonus_buf,
                    respect_case,
                    &self.rank_buf,
                    self.use_last_match,
                    &banding,
                )
            }
        } else {
            let mut bufs = self
                .char_buf
                .get_or(|| RefCell::new((Vec::new(), Vec::new())))
                .borrow_mut();
            let (ref mut pat_buf, ref mut cho_buf) = *bufs;
            pat_buf.clear();
            pat_buf.extend(pattern.chars());
            cho_buf.clear();
            cho_buf.extend(choice.chars());
            let respect_case = self.respect_case(pat_buf);
            if self.allow_typos && !cheap_typo_prefilter(pat_buf, cho_buf, respect_case) {
                return None;
            }
            // Compute banding before bonuses — rejects non-matches without allocating.
            let banding = if self.allow_typos {
                compute_banding::<true, char>(pat_buf, cho_buf, respect_case)?
            } else {
                compute_banding::<false, char>(pat_buf, cho_buf, respect_case)?
            };
            let mut bonus_buf = self.bonus_buf.get_or(|| RefCell::new(Vec::new())).borrow_mut();
            precompute_bonuses(cho_buf, &mut bonus_buf);
            if self.allow_typos {
                range_dp::<true, _>(
                    cho_buf,
                    pat_buf,
                    &bonus_buf,
                    respect_case,
                    &self.rank_buf,
                    self.use_last_match,
                    &banding,
                )
            } else {
                range_dp::<false, _>(
                    cho_buf,
                    pat_buf,
                    &bonus_buf,
                    respect_case,
                    &self.rank_buf,
                    self.use_last_match,
                    &banding,
                )
            }
        };
        range.map(|(s, b, e)| (ScoreType::from(s), b, e))
    }
}

// ---------------------------------------------------------------------------
// FuzzyMatcher trait implementation
// ---------------------------------------------------------------------------

impl FuzzyMatcher for ArinaeMatcher {
    fn fuzzy_match(&self, choice: &str, pattern: &str) -> Option<ScoreType> {
        self.fuzzy_match_range(choice, pattern).map(|x| x.0)
    }

    fn fuzzy_match_range(&self, choice: &str, pattern: &str) -> Option<(ScoreType, usize, usize)> {
        if let [needle] = pattern.as_bytes()
            && !self.allow_typos
            && choice.is_ascii()
        {
            return self.single_ascii_range(choice.as_bytes(), *needle, self.respect_case(pattern.as_bytes()));
        }
        self.run_range(choice, pattern)
    }

    fn fuzzy_indices(&self, choice: &str, pattern: &str) -> Option<(ScoreType, MatchIndices)> {
        self.run(choice, pattern, true)
    }
}
