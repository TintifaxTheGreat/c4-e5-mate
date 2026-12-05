//! Asserts node counts for dense positions with mates from 15 plies up.
//!
//! Positions are drawn from an external mate corpus, filtered to at least 16
//! pieces so they are genuinely dense rather than endgames that happen to be
//! deep — see `plans/` for which corpus and how the sample was taken. The
//! cases are a graded sample, ordered by cost rather than by mate length,
//! because mate length is a poor predictor of difficulty: what drives cost is
//! how forced the lines are, not how long they run.
//!
//! Three rules carried over from `benchmark.rs`:
//!
//! - Node counts are asserted because they are deterministic. Wall times are
//!   reported only; they drift about 10% between batches on this machine.
//! - Baselines are measured via `mate_distance()`, the pure search. The CLI's
//!   default `best` format additionally evaluates every root move to collect
//!   all optimal ones, so CLI figures are legitimately higher and must not be
//!   compared against these.
//! - Every case is `#[ignore]`d. In the dev profile these cost roughly 3.5x
//!   their release time, which is far too slow for `cargo test`.
//!
//! The table size is pinned with `with_memo_mb(MEMO_MB)` rather than left at
//! the default. Node counts depend on table size, so a suite that uses the
//! default is invalidated every time the default changes.

use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;
use std::time::Instant;

/// Table size these baselines were measured at, in megabytes.
///
/// Pinned deliberately so the baselines survive changes to the default.
const MEMO_MB: usize = 256;

/// One graded case.
///
/// `mate_moves` is the published solution length from the corpus, in moves, so
/// `plies` is `2 * mate_moves - 1`. `pieces` is recorded because density is
/// the property being sampled for.
struct Case {
    name: &'static str,
    fen: &'static str,
    mate_moves: usize,
    pieces: usize,
    nodes: u64,
    note: &'static str,
    budget_secs: f64,
}

impl Case {
    fn plies(&self) -> usize {
        2 * self.mate_moves - 1
    }
}

/// The graded sample, ordered by cost rather than by depth.
const CASES: &[Case] = &[
    Case {
        name: "m10-a",
        fen: "1q2B2q/2q1B1q1/3qkq2/qrr1rRRQ/3QKQ2/2Q3Q1/1Q2n2Q/Q3n3 w - -",
        mate_moves: 10,
        pieces: 26,
        nodes: 2_552,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m12-a",
        fen: "5k2/p1p1pPpK/p3P1P1/6p1/8/p1p4P/P1P5/8 w - -",
        mate_moves: 12,
        pieces: 16,
        nodes: 38_001,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m10-b",
        fen: "7K/1p2p1p1/4P1Pk/1P4pP/2Bp2P1/p7/P2P4/8 w - -",
        mate_moves: 10,
        pieces: 16,
        nodes: 67_342,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m12-b",
        fen: "8/3P1p1p/1p3P1P/pPp5/k1P1p3/1pP5/1P2P3/K7 w - -",
        mate_moves: 12,
        pieces: 17,
        nodes: 93_055,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m8-a",
        fen: "1K6/8/8/8/Qp6/6p1/1pppppp1/1kqbbrrn w - -",
        mate_moves: 8,
        pieces: 17,
        nodes: 1_139_570,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m9-a",
        fen: "1K6/8/8/Q7/8/1p4p1/1pppppp1/1kqbbrrn w - -",
        mate_moves: 9,
        pieces: 17,
        nodes: 2_922_494,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m11-a",
        fen: "1n4br/5p1k/p4p1P/p1p2p1K/P1P2p1P/5P2/3N3P/8 w - -",
        mate_moves: 11,
        pieces: 19,
        nodes: 784_336,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m8-b",
        fen: "1K6/pp6/qrkBB3/pbP2P2/p1p5/P1P2P2/4P3/8 w - -",
        mate_moves: 8,
        pieces: 18,
        nodes: 1_155_269,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 60.0,
    },
    Case {
        name: "m11-b",
        fen: "8/1p1p1p2/3P1P2/PP3p2/p4P1p/2p2P1k/P1P3pB/6K1 w - -",
        mate_moves: 11,
        pieces: 19,
        nodes: 3_236_632,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 60.0,
    },
    Case {
        name: "m12-c",
        fen: "8/3p1p1p/3P1P1P/8/4B1p1/2p1p1P1/p1p1P1R1/kbK5 w - -",
        mate_moves: 12,
        pieces: 18,
        nodes: 296_313,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 60.0,
    },
    Case {
        name: "m8-c",
        fen: "1b2r3/2B2n2/k2P2b1/3n2Pp/3P3P/2P1qBK1/2Q1p3/8 w - -",
        mate_moves: 8,
        pieces: 18,
        nodes: 379_966,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 180.0,
    },
    Case {
        name: "m10-c",
        fen: "8/3p4/4p3/N5pr/3p4/pK3p2/rpp3b1/kqbn4 w - -",
        mate_moves: 10,
        pieces: 17,
        nodes: 4_351_203,
        note: "weighted defender sort + delayed check incl. pawns, 2026-12-04 at 256 MB",
        budget_secs: 180.0,
    },
];

struct Outcome {
    nodes: u64,
    elapsed: std::time::Duration,
    truncated: bool,
    distance: Option<usize>,
}

fn run_case(case: &Case) -> Outcome {
    let fen = normalise(case.fen).expect("valid FEN");
    let p = Position::new(fen, case.plies())
        .with_memo_mb(MEMO_MB)
        .with_time_budget(std::time::Duration::from_secs_f64(case.budget_secs));
    let started = Instant::now();
    let distance = p.mate_distance();
    let elapsed = started.elapsed();
    let stats = p.stats();
    Outcome {
        nodes: stats.nodes,
        elapsed,
        truncated: p.was_truncated(),
        distance,
    }
}

fn header() {
    println!(
        "{:14} {:>3} {:>3} {:>14}  {:>8}  {:>9}  note",
        "case", "#", "pcs", "nodes", "delta", "wall"
    );
}

fn report(case: &Case, o: &Outcome) {
    let delta = if case.nodes == 0 {
        f64::NAN
    } else {
        100.0 * (o.nodes as f64 - case.nodes as f64) / case.nodes as f64
    };
    println!(
        "{:14} {:>3} {:>3} {:>14}  {:+7.2}%  {:>7.3} s  {}",
        case.name,
        case.mate_moves,
        case.pieces,
        o.nodes,
        delta,
        o.elapsed.as_secs_f64(),
        case.note,
    );
}

/// Runs every case, reporting all of them before failing on any.
///
/// Collecting all problems first means one run yields every new number after
/// a deliberate search change, instead of re-measuring one failure at a time.
#[test]
#[ignore]
fn dense_deep() {
    if CASES.is_empty() {
        println!("SKIP: no cases yet; run measure_dense_deep to populate them");
        return;
    }
    header();
    let mut problems: Vec<String> = Vec::new();
    for case in CASES {
        let o = run_case(case);
        report(case, &o);
        if o.truncated {
            problems.push(format!(
                "{}: exceeded its {} s budget, so the node count is meaningless",
                case.name, case.budget_secs
            ));
            continue;
        }
        let expected_plies = case.plies();
        match o.distance {
            Some(d) if d == expected_plies => {}
            Some(d) => problems.push(format!(
                "{}: proved mate in {} plies, but the corpus says {} ({} moves)",
                case.name, d, expected_plies, case.mate_moves
            )),
            None => problems.push(format!(
                "{}: proved no mate within {} plies, but the corpus says there is one",
                case.name, expected_plies
            )),
        }
        if o.nodes != case.nodes {
            let delta = 100.0 * (o.nodes as f64 - case.nodes as f64) / case.nodes as f64;
            problems.push(format!(
                "{}: node count {} != baseline {} ({:+.2}%)",
                case.name, o.nodes, case.nodes, delta
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "{} problem(s):\n  {}\n\nA node-count change is expected if the search changed. \
         Fix: update every baseline AND its note in the same commit.",
        problems.len(),
        problems.join("\n  ")
    );
}

/// Prints measured node counts without asserting them, for re-baselining.
///
/// Run with `cargo test --release --test dense_deep -- --ignored --nocapture
/// measure_dense_deep`.
#[test]
#[ignore]
fn measure_dense_deep() {
    header();
    for case in CASES {
        let o = run_case(case);
        report(case, &o);
        println!(
            "        nodes: {:>14},  distance: {:?} plies,  truncated: {}",
            o.nodes, o.distance, o.truncated
        );
    }
}
