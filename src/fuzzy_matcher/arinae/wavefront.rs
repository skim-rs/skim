//! Anti-diagonal ("wavefront") version of the range DP, for ASCII patterns of
//! at most 8 chars on `x86_64` (SSE2) and `aarch64` (NEON). Both are part of
//! the baseline of these targets.
//!
//! Cell `(i, j)` only depends on `(i-1, j-1)`, `(i-1, j)` and `(i, j-1)`, so all
//! the cells of an anti-diagonal (`i + j` constant) are independent. With one
//! `i16` lane per pattern row, one SIMD step computes a whole anti-diagonal:
//! about `m + n` steps instead of `n * m` cells. Each lane does exactly the
//! arithmetic of `compute_cell` (wrapping `i16` ops, like a release build) on
//! the band of `full_dp`, so the result is the same as `full_dp` + traceback.

#![cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]

use std::cell::RefCell;

use thread_local::ThreadLocal;

use super::Score;
use super::algo::TracebackMatches;
use super::banding::{BandingInfo, typo_vband_row};
use super::constants::{CONSECUTIVE_BONUS, GAP_EXTEND, GAP_OPEN, MATCH_BONUS, MISMATCH_PENALTY, TYPO_PENALTY};
use simd::{V, add, and, andnot, eq, gt, lanes, max, narrow, or, shift_in, splat, sub, to_array, xor};

/// The 8 x `i16` vector operations of the kernel.
///
/// SAFETY of each intrinsic call: SSE2 / NEON are always enabled on these targets.
#[cfg(target_arch = "x86_64")]
mod simd {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi16, _mm_and_si128, _mm_andnot_si128, _mm_cmpeq_epi16, _mm_cmpgt_epi16, _mm_cvtsi128_si64,
        _mm_insert_epi16, _mm_max_epi16, _mm_or_si128, _mm_packus_epi16, _mm_set1_epi16, _mm_setr_epi16,
        _mm_slli_si128, _mm_sub_epi16, _mm_xor_si128,
    };

    pub(super) type V = __m128i;

    #[inline(always)]
    pub(super) fn splat(x: i16) -> V {
        unsafe { _mm_set1_epi16(x) }
    }
    #[inline(always)]
    pub(super) fn lanes(a: [i16; 8]) -> V {
        unsafe { _mm_setr_epi16(a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]) }
    }
    #[inline(always)]
    pub(super) fn add(a: V, b: V) -> V {
        unsafe { _mm_add_epi16(a, b) }
    }
    #[inline(always)]
    pub(super) fn sub(a: V, b: V) -> V {
        unsafe { _mm_sub_epi16(a, b) }
    }
    #[inline(always)]
    pub(super) fn and(a: V, b: V) -> V {
        unsafe { _mm_and_si128(a, b) }
    }
    /// `!a & b`
    #[inline(always)]
    pub(super) fn andnot(a: V, b: V) -> V {
        unsafe { _mm_andnot_si128(a, b) }
    }
    #[inline(always)]
    pub(super) fn or(a: V, b: V) -> V {
        unsafe { _mm_or_si128(a, b) }
    }
    #[inline(always)]
    pub(super) fn xor(a: V, b: V) -> V {
        unsafe { _mm_xor_si128(a, b) }
    }
    #[inline(always)]
    pub(super) fn max(a: V, b: V) -> V {
        unsafe { _mm_max_epi16(a, b) }
    }
    #[inline(always)]
    pub(super) fn eq(a: V, b: V) -> V {
        unsafe { _mm_cmpeq_epi16(a, b) }
    }
    #[inline(always)]
    pub(super) fn gt(a: V, b: V) -> V {
        unsafe { _mm_cmpgt_epi16(a, b) }
    }
    /// Moves each lane up by one; lane 0 gets `x`.
    #[inline(always)]
    pub(super) fn shift_in(v: V, x: i16) -> V {
        unsafe { _mm_insert_epi16::<0>(_mm_slli_si128::<2>(v), i32::from(x)) }
    }
    #[inline(always)]
    pub(super) fn to_array(v: V) -> [i16; 8] {
        // SAFETY: same size, and every bit pattern is a valid `[i16; 8]`.
        unsafe { std::mem::transmute(v) }
    }
    /// The lanes as bytes, saturated to `0..=255`.
    #[inline(always)]
    pub(super) fn narrow(v: V) -> [u8; 8] {
        unsafe { _mm_cvtsi128_si64(_mm_packus_epi16(v, v)) }.to_le_bytes()
    }
}

#[cfg(target_arch = "aarch64")]
mod simd {
    use std::arch::aarch64::{
        int16x8_t, vaddq_s16, vandq_s16, vbicq_s16, vceqq_s16, vcgtq_s16, vdupq_n_s16, veorq_s16, vextq_s16, vmaxq_s16,
        vorrq_s16, vqmovun_s16, vreinterpretq_s16_u16, vsetq_lane_s16, vsubq_s16,
    };

    pub(super) type V = int16x8_t;

    #[inline(always)]
    pub(super) fn splat(x: i16) -> V {
        unsafe { vdupq_n_s16(x) }
    }
    #[inline(always)]
    pub(super) fn lanes(a: [i16; 8]) -> V {
        // SAFETY: same size, and every bit pattern is a valid `int16x8_t`.
        unsafe { std::mem::transmute(a) }
    }
    #[inline(always)]
    pub(super) fn add(a: V, b: V) -> V {
        unsafe { vaddq_s16(a, b) }
    }
    #[inline(always)]
    pub(super) fn sub(a: V, b: V) -> V {
        unsafe { vsubq_s16(a, b) }
    }
    #[inline(always)]
    pub(super) fn and(a: V, b: V) -> V {
        unsafe { vandq_s16(a, b) }
    }
    /// `!a & b`
    #[inline(always)]
    pub(super) fn andnot(a: V, b: V) -> V {
        unsafe { vbicq_s16(b, a) }
    }
    #[inline(always)]
    pub(super) fn or(a: V, b: V) -> V {
        unsafe { vorrq_s16(a, b) }
    }
    #[inline(always)]
    pub(super) fn xor(a: V, b: V) -> V {
        unsafe { veorq_s16(a, b) }
    }
    #[inline(always)]
    pub(super) fn max(a: V, b: V) -> V {
        unsafe { vmaxq_s16(a, b) }
    }
    #[inline(always)]
    pub(super) fn eq(a: V, b: V) -> V {
        unsafe { vreinterpretq_s16_u16(vceqq_s16(a, b)) }
    }
    #[inline(always)]
    pub(super) fn gt(a: V, b: V) -> V {
        unsafe { vreinterpretq_s16_u16(vcgtq_s16(a, b)) }
    }
    /// Moves each lane up by one; lane 0 gets `x`.
    #[inline(always)]
    pub(super) fn shift_in(v: V, x: i16) -> V {
        unsafe { vsetq_lane_s16::<0>(x, vextq_s16::<7>(vdupq_n_s16(0), v)) }
    }
    #[inline(always)]
    pub(super) fn to_array(v: V) -> [i16; 8] {
        // SAFETY: same size, and every bit pattern is a valid `[i16; 8]`.
        unsafe { std::mem::transmute(v) }
    }
    /// The lanes as bytes, saturated to `0..=255`.
    #[inline(always)]
    pub(super) fn narrow(v: V) -> [u8; 8] {
        // SAFETY: same size, and every bit pattern is a valid `[u8; 8]`.
        unsafe { std::mem::transmute(vqmovun_s16(v)) }
    }
}

/// Number of lanes, i.e. the longest pattern this kernel handles.
pub(super) const LANES: usize = 8;

/// Scratch buffers: directions per (anti-diagonal, lane), last-row scores,
/// and the case-folded choice.
#[derive(Default, Debug)]
pub(super) struct WaveBufs {
    dirs: Vec<u8>,
    last_row: Vec<Score>,
    folded: Vec<u8>,
}

/// Range DP on anti-diagonals. Needs `1 <= pat.len() <= LANES`. Returns
/// `(score, begin, end)` like `range_dp`, or `Err(())` when the choice is too
/// long for `i16` column indices (the caller then uses `range_dp`).
#[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::result_unit_err,
    clippy::many_single_char_names
)]
pub(super) fn wavefront_range_dp<const ALLOW_TYPOS: bool>(
    cho: &[u8],
    pat: &[u8],
    bonuses: &[Score],
    respect_case: bool,
    bufs: &ThreadLocal<RefCell<WaveBufs>>,
    use_last_match: bool,
    banding: &BandingInfo,
) -> Result<Option<(Score, usize, usize)>, ()> {
    let n = pat.len();
    let m = cho.len();
    assert!((1..=LANES).contains(&n) && bonuses.len() >= m);

    let j_start = banding.j_first;
    let col_off = j_start - 1;
    // Matrix columns jm = 1..=cols are choice columns j = jm + col_off.
    let cols = m - col_off;
    let steps = n + cols + 1; // anti-diagonals d = i + jm, from 2 to n + cols
    // Lane column indices are i16.
    i16::try_from(steps).map_err(|_| ())?;
    let cols_i16 = i16::try_from(cols).map_err(|_| ())?;

    let mut guard = bufs.get_or(|| RefCell::new(WaveBufs::default())).borrow_mut();
    let WaveBufs { dirs, last_row, folded } = &mut *guard;
    dirs.clear();
    dirs.resize(steps * LANES, 0);
    last_row.clear();
    last_row.resize(cols + 1, 0);
    let window = &cho[col_off..];
    let window: &[u8] = if respect_case {
        window
    } else {
        folded.clear();
        folded.extend(window.iter().map(u8::to_ascii_lowercase));
        folded
    };
    let bonus_window = &bonuses[col_off..m];

    // Per-lane constants. Lane l is pattern row i = l + 1.
    let mut pat_lanes = [-1i16; LANES]; // -1 never equals a byte
    for (l, &p) in pat.iter().enumerate() {
        pat_lanes[l] = i16::from(if respect_case { p } else { p.to_ascii_lowercase() });
    }
    // In exact mode the band of row i starts at jm = i (V-band of full_dp);
    // in typo mode at jm = 1 (the band is wider than the pattern).
    let lane_lo: [i16; LANES] = if ALLOW_TYPOS {
        [1; LANES]
    } else {
        [1, 2, 3, 4, 5, 6, 7, 8]
    };

    let pat_v = lanes(pat_lanes);
    let lo_minus_1 = sub(lanes(lane_lo), splat(1));
    let cols_plus_1 = splat(cols_i16 + 1);
    // jm of each lane is (d - 1) - l.
    let lane_idx = lanes([0, 1, 2, 3, 4, 5, 6, 7]);
    let lane0 = lanes([-1, 0, 0, 0, 0, 0, 0, 0]);
    let ones = splat(-1);
    let zero = splat(0);
    let consecutive = splat(CONSECUTIVE_BONUS);
    let match_bonus = splat(MATCH_BONUS);
    let mismatch = splat(MISMATCH_PENALTY);
    let typo = splat(TYPO_PENALTY);
    let gap_extend = splat(GAP_EXTEND);
    let gap_extra = splat(GAP_OPEN - GAP_EXTEND);
    let one = splat(1);
    let two = splat(2);
    let three = splat(3);
    // a >= b  <=>  !(b > a)
    let ge = |a: V, b: V| xor(gt(b, a), ones);

    // Rolling anti-diagonals d-1 and d-2: scores and "dir is Diag" masks.
    let (mut s1, mut g1, mut s2, mut g2) = (zero, zero, zero, zero);
    // Sliding windows: lane l holds the choice char / bonus at jm = d - 1 - l.
    let (mut chars, mut bon) = (zero, zero);
    let last_lane = n - 1;

    // Zip with the rows of `dirs` so that the stores need no bounds check.
    for (d, dirs_row) in (2..steps).zip(dirs.as_chunks_mut::<LANES>().0.iter_mut().skip(2)) {
        // Lane 0 gets jm = d - 1; past the end it gets junk (out of band).
        let new_jm = d - 1;
        let (c, b) = if new_jm <= cols {
            (i16::from(window[new_jm - 1]), bonus_window[new_jm - 1])
        } else {
            (-1, 0)
        };
        chars = shift_in(chars, c);
        bon = shift_in(bon, b);
        // Row 0 is zero: lane 0 reads zeros from "lane -1".
        let diag = shift_in(s2, 0);
        let diag_was_diag = shift_in(g2, 0);
        let up = shift_in(s1, 0);
        let left = s1;
        let left_was_diag = g1;

        // Truncation is fine: d < steps fits in i16 (checked above).
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let jm = sub(splat((d - 1) as i16), lane_idx);
        let in_band = and(gt(jm, lo_minus_1), gt(cols_plus_1, jm));
        let is_match = eq(chars, pat_v);

        // --- Same arithmetic as `compute_cell` ---
        // bonus = (bonus_j + CONSECUTIVE * diag_was_diag) * (1 + is_first)
        let bonus = add(bon, and(consecutive, diag_was_diag));
        let bonus = add(bonus, and(bonus, lane0));
        let match_val = and(add(add(diag, match_bonus), bonus), is_match);
        let diag_val = if ALLOW_TYPOS {
            or(match_val, andnot(is_match, sub(diag, mismatch)))
        } else {
            match_val
        };
        let up_val = if ALLOW_TYPOS { sub(up, typo) } else { zero };
        let left_val = sub(left, add(gap_extend, and(gap_extra, left_was_diag)));
        let best = max(max(diag_val, up_val), left_val);
        let diag_wins = if ALLOW_TYPOS {
            and(ge(diag_val, up_val), ge(diag_val, left_val))
        } else {
            and(is_match, ge(diag_val, left_val))
        };
        let up_wins = if ALLOW_TYPOS {
            andnot(diag_wins, ge(up_val, left_val))
        } else {
            zero
        };
        // dir = Left(3) - up_wins - 2 * diag_wins; None (0) unless best > 0.
        let dir = sub(sub(three, and(up_wins, one)), and(diag_wins, two));
        let keep = and(gt(best, zero), in_band);
        let dir = and(dir, keep);
        // Cells outside the band are zero with no direction, as in full_dp.
        let s0 = and(best, in_band);
        let g0 = eq(dir, one);

        dirs_row.copy_from_slice(&narrow(dir));
        // Lane n - 1 is the last row, at jm = d - n.
        if let Some(jm) = d.checked_sub(n)
            && (1..=cols).contains(&jm)
        {
            last_row[jm] = to_array(s0)[last_lane];
        }

        s2 = s1;
        g2 = g1;
        s1 = s0;
        g1 = g0;
    }

    // Find best score in the last row, same scan as `full_dp`.
    let (last_j_lo, last_j_hi) = if ALLOW_TYPOS {
        typo_vband_row(n, m, banding.bandwidth, banding.j_first)
    } else {
        let (lo, hi) = banding.row_bounds.as_ref().ok_or(())?;
        (lo[n - 1], hi[n - 1])
    };
    let last_j_lo = last_j_lo.max(j_start);
    let mut best_score: Score = 0;
    let mut best_j = 0usize;
    if last_j_lo <= last_j_hi && last_j_lo <= m {
        for j in last_j_lo..=last_j_hi {
            let s = last_row[j - col_off];
            // When use_last_match: `>=` keeps overwriting best_j so the
            // rightmost tied column wins. Otherwise strict `>` means the
            // leftmost (first) column with the best score wins.
            let better = if use_last_match {
                s >= best_score && s > 0
            } else {
                s > best_score
            };
            best_score = if better { s } else { best_score };
            best_j = if better { j } else { best_j };
        }
    }
    if best_score <= 0 {
        return Ok(None);
    }

    // Traceback of `full_dp` on the directions.
    let mut i = n;
    let mut j = best_j;
    let mut matched = TracebackMatches::default();
    while i > 0 && j >= j_start {
        let jm = j - col_off;
        match dirs[(i + jm) * LANES + i - 1] {
            1 => {
                // Dir::Diag
                let (a, b) = (pat[i - 1], cho[j - 1]);
                if a == b || (!respect_case && a.eq_ignore_ascii_case(&b)) {
                    matched.push(j - 1);
                }
                i -= 1;
                j -= 1;
            }
            2 => i -= 1, // Dir::Up
            3 => j -= 1, // Dir::Left
            _ => break,  // Dir::None
        }
    }
    Ok(matched.finish(best_score, banding.min_true_matches))
}
