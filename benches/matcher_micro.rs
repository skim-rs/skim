#![allow(missing_docs, clippy::pedantic)]

//! Microbenchmark that isolates the fuzzy matcher DP from all other overhead
//! (I/O, threading, sorting).
//!
//! Matchers are prepared for the needle, like in skim. The `_unprepared`
//! benches skip `FuzzyMatcher::prepare` to measure what it saves.

use std::fs;

use criterion::{Criterion, criterion_group, criterion_main};

use skim::CaseMatching;
use skim::fuzzy_matcher::FuzzyMatcher;
use skim::fuzzy_matcher::arinae::ArinaeMatcher;
#[cfg(feature = "frizbee")]
use skim::fuzzy_matcher::frizbee::FrizbeeMatcher;
use skim::prelude::SkimMatcherV2;

const NEEDLE: &str = "test";

fn load_lines() -> Vec<String> {
    let data = fs::read_to_string("benches/fixtures/100K.txt").expect("100K.txt missing");
    data.lines().map(|l| l.to_string()).collect()
}

/// Counts the lines for which `matches` succeeds.
fn bench<M: FuzzyMatcher>(c: &mut Criterion, lines: &[String], name: &str, m: M, matches: fn(&M, &str) -> bool) {
    c.bench_function(name, |b| {
        b.iter(|| lines.iter().filter(|line| matches(&m, line)).count());
    });
}

fn indices<M: FuzzyMatcher>(m: &M, line: &str) -> bool {
    m.fuzzy_indices(line, NEEDLE).is_some()
}

fn range<M: FuzzyMatcher>(m: &M, line: &str) -> bool {
    m.fuzzy_match_range(line, NEEDLE).is_some()
}

fn score<M: FuzzyMatcher>(m: &M, line: &str) -> bool {
    m.fuzzy_match(line, NEEDLE).is_some()
}

fn bench_matcher(c: &mut Criterion) {
    let lines = load_lines();
    let lines = &lines;

    let skim_v2 = || SkimMatcherV2::default().smart_case();
    bench(c, lines, "micro_skim_v2", skim_v2().prepare(NEEDLE), indices);
    bench(c, lines, "micro_skim_v2_unprepared", skim_v2(), indices);

    #[cfg(feature = "frizbee")]
    {
        let frizbee = |typos| {
            FrizbeeMatcher::default()
                .case(CaseMatching::Smart)
                .max_typos(Some(typos))
        };
        bench(c, lines, "micro_frizbee_score", frizbee(0).prepare(NEEDLE), score);
        bench(c, lines, "micro_frizbee", frizbee(0).prepare(NEEDLE), indices);
        bench(c, lines, "micro_frizbee_unprepared", frizbee(0), indices);
        bench(c, lines, "micro_typos_frizbee", frizbee(1).prepare(NEEDLE), indices);
    }

    let arinae = |typos| ArinaeMatcher::new(CaseMatching::Smart, typos, false);
    bench(c, lines, "micro_arinae", arinae(false).prepare(NEEDLE), indices);
    bench(c, lines, "micro_arinae_unprepared", arinae(false), indices);
    bench(c, lines, "micro_arinae_range", arinae(false).prepare(NEEDLE), range);
    bench(c, lines, "micro_arinae_score", arinae(false).prepare(NEEDLE), score);
    bench(c, lines, "micro_typos_arinae", arinae(true).prepare(NEEDLE), indices);
    bench(
        c,
        lines,
        "micro_typos_arinae_range",
        arinae(true).prepare(NEEDLE),
        range,
    );
    bench(
        c,
        lines,
        "micro_typos_arinae_score",
        arinae(true).prepare(NEEDLE),
        score,
    );
}

criterion_group!(benches, bench_matcher);
criterion_main!(benches);
