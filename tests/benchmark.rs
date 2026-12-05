//! Asserts node counts for a small set of canonical positions.
//!
//! Node counts are deterministic, so a regression can fail a test instead of
//! needing to be noticed. Wall times drift ±10% within an hour on this
//! machine, so they are only reported, never asserted — asserting them would
//! make the suite flaky and it would end up ignored.
//!
//! Budget rule: a case belongs in `FAST` only if it costs under roughly 1.5 s
//! in the dev profile, because that is what `cargo test` pays. Everything else
//! goes behind `#[ignore]` and is run in release. The dev profile
//! (`opt-level = 1`) is about 3.5x slower than release, so size cases against
//! dev, not release.
//!
//! These baselines are measured via `mate_distance()`, the pure search. The
//! CLI's default `best` format additionally re-evaluates every root move to
//! collect all optimal moves, which costs extra nodes when a mate is found —
//! 183,764 at dense-13. So README and plan figures taken from the CLI are
//! legitimately higher than these, and the two must not be compared.
//! Positions with no mate agree on both paths.

use c4_e5_mate::mate_finder::epd::parse_file;
use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;
use std::time::Instant;

/// Table size these baselines were measured at, in megabytes.
///
/// Pinned so future default changes cannot invalidate these baselines.
/// Follows the same convention as `dense_deep.rs`.
const MEMO_MB: usize = 256;

/// A benchmark case: position, depth, whether `--forced` applies, the expected
/// node count, what last changed it, and a wall-clock budget.
///
/// The budget exists to convert a hang into a failure, not to detect modest
/// slowdowns, so it is deliberately generous. It must also accommodate the dev
/// profile, which is roughly 3.5x slower than release, since `cargo test`
/// runs in dev.
struct Case {
    name: &'static str,
    fen: &'static str,
    plies: usize,
    forced: bool,
    nodes: u64,
    note: &'static str,
    budget_secs: f64,
}

const FAST: &[Case] = &[
    Case {
        name: "dense-11",
        fen: "7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1",
        plies: 11,
        forced: false,
        nodes: 500_784,
        note: "attacker-killer move ordering at alpha nodes, 2026-12-05 at 256 MB",
        budget_secs: 10.0,
    },
    Case {
        name: "sparse-15",
        fen: "4k3/8/8/8/8/8/8/3RK3 w - - 0 1",
        plies: 15,
        forced: false,
        nodes: 835_553,
        note: "attacker-killer move ordering at alpha nodes, 2026-12-05 at 256 MB",
        budget_secs: 5.0,
    },
];

const SLOW: &[Case] = &[
    Case {
        name: "tactical-11",
        fen: "1n6/1P2N1pP/2bq4/K6B/8/1r3N1k/p2R2p1/5Qr1 w",
        plies: 11,
        forced: false,
        nodes: 28_730,
        note: "attacker-killer move ordering at alpha nodes, 2026-12-05 at 256 MB",
        budget_secs: 60.0,
    },
    Case {
        name: "dense-13",
        fen: "7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1",
        plies: 13,
        forced: false,
        nodes: 4_892_379,
        note: "attacker-killer move ordering at alpha nodes, 2026-12-05 at 256 MB",
        budget_secs: 180.0,
    },
    Case {
        name: "forced-31",
        fen: "1n6/1P2N1pP/2bq4/K6B/8/1r3N1k/p2R2p1/5Qr1 w",
        plies: 31,
        forced: true,
        nodes: 35_753_623,
        note: "attacker-killer move ordering at alpha nodes, 2026-12-05 at 256 MB",
        budget_secs: 600.0,
    },
];

fn run_case(case: &Case) -> (u64, std::time::Duration, bool) {
    let fen = normalise(case.fen).expect("valid FEN");
    let mut p = Position::new(fen, case.plies);
    if case.forced {
        p = p.with_forced();
    }
    let p = p
        .with_memo_mb(MEMO_MB)
        .with_time_budget(std::time::Duration::from_secs_f64(case.budget_secs));
    let started = Instant::now();
    p.mate_distance();
    let elapsed = started.elapsed();
    (p.stats().nodes, elapsed, p.was_truncated())
}

fn report(case: &Case, nodes: u64, elapsed: std::time::Duration) {
    let delta = 100.0 * (nodes as f64 - case.nodes as f64) / case.nodes as f64;
    println!(
        "{:12} {:>12}  {:+6.2}%  {:>8.3} s  {}",
        case.name,
        nodes,
        delta,
        elapsed.as_secs_f64(),
        case.note,
    );
}

fn assert_nodes(case: &Case, nodes: u64, elapsed: std::time::Duration, truncated: bool) {
    assert!(
        !truncated,
        "{}: exceeded its {} s budget — the search was stopped, so the node count is meaningless. \
         Either the search regressed badly or this machine is far slower than the one the budget was set on.",
        case.name, case.budget_secs
    );
    report(case, nodes, elapsed);
    if nodes != case.nodes {
        let delta = 100.0 * (nodes as f64 - case.nodes as f64) / case.nodes as f64;
        panic!(
            "{}: node count {} != baseline {} ({:+.2}%)\n  note: {}\n  A change here is expected if the search changed.\n  Fix: update the baseline AND the note in the same commit.",
            case.name,
            nodes,
            case.nodes,
            delta,
            case.note,
        );
    }
}

#[test]
fn benchmark_fast() {
    println!(
        "{:12} {:>12}  {:>8}  {:>8}  note",
        "case", "nodes", "delta", "wall"
    );
    for case in FAST {
        let (nodes, elapsed, truncated) = run_case(case);
        assert_nodes(case, nodes, elapsed, truncated);
    }
}

/// The budgets exist to catch a hang, not to police performance. If a case is
/// within a small factor of its budget, the budget is too tight and will start
/// failing on slower machines.
#[test]
fn fast_cases_are_far_inside_their_budgets() {
    for case in FAST {
        let (_, elapsed, truncated) = run_case(case);
        assert!(!truncated, "{} truncated", case.name);
        let used = elapsed.as_secs_f64() / case.budget_secs;
        assert!(
            used < 0.5,
            "{} used {:.0}% of its budget; raise the budget or move the case to SLOW",
            case.name,
            used * 100.0
        );
    }
}

/// Runs the slow benchmark cases. In the dev profile these take roughly 9 s
/// (tactical-11), 30 s (dense-13) and several minutes (forced-31), so they are
/// excluded from the default suite. Run them in release with
/// `cargo test --release --test benchmark -- --ignored`, where they cost about
/// 2.6 s, 10 s and 43 s respectively.
#[test]
#[ignore]
fn benchmark_slow() {
    println!(
        "{:12} {:>12}  {:>8}  {:>8}  note",
        "case", "nodes", "delta", "wall"
    );
    for case in SLOW {
        let (nodes, elapsed, truncated) = run_case(case);
        assert_nodes(case, nodes, elapsed, truncated);
    }
}

/// Gates the 111-entry `#1`-`#4` slice of an external mate corpus on its node
/// total.
///
/// The node total is deterministic, so it is asserted; wall time is only
/// reported, since machine drift scales every position together.
///
/// The corpus path comes from `C4E5_CORPUS_EPD` and the file is never vendored,
/// so this skips cleanly when the variable is unset or the file is missing. It
/// used to hard-code one machine's absolute path, which skipped silently
/// everywhere else and so asserted nothing at all.
#[test]
#[ignore]
fn corpus_111() {
    let Some(corpus) = std::env::var_os("C4E5_CORPUS_EPD") else {
        println!("SKIP: C4E5_CORPUS_EPD is unset; set it to an EPD file of `FEN bm #N;` lines");
        return;
    };
    let corpus = std::path::PathBuf::from(corpus);
    let path = corpus.as_path();
    if !path.exists() {
        println!("SKIP: corpus not found at {}", path.display());
        return;
    }
    let entries = parse_file(path).expect("parse corpus");
    let slice: Vec<_> = entries
        .iter()
        .filter(|e| matches!(e.mate_in, Some(n) if (1..=4).contains(&n)))
        .collect();
    println!("corpus slice: {} entries", slice.len());
    let started = Instant::now();
    let mut solved = 0usize;
    let mut nodes = 0u64;
    for e in &slice {
        let n = e.mate_in.expect("filtered") as usize;
        let p = Position::new(e.fen.clone(), 2 * n - 1).with_memo_mb(MEMO_MB);
        if p.mate_distance() == Some(2 * n - 1) {
            solved += 1;
        }
        nodes += p.stats().nodes;
    }
    println!(
        "corpus 111: solved {}/{}  nodes {}  wall {:.3} s",
        solved,
        slice.len(),
        nodes,
        started.elapsed().as_secs_f64()
    );
    assert_eq!(solved, slice.len(), "every #1-#4 entry should be solved");
    assert_eq!(slice.len(), 111, "the #1-#4 slice should hold 111 entries");
    assert_eq!(
        nodes, 1_979_657,
        "corpus node total changed. This is deterministic, so a change means the \
         search changed. If that was intended, update this figure and say what changed. \
         Last change: attacker-killer move ordering at alpha nodes, 2026-12-05."
    );
}
