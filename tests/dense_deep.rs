//! Asserts node counts for dense positions with mates from 15 plies up.
//!
//! Why this file exists separately from `benchmark.rs`: that suite's deepest
//! dense case, `dense-13`, finds a mate in 7, so iterative deepening stops at
//! 13 plies and raising `--max-ply` on it changes nothing. It therefore cannot
//! measure the class the project actually cares about — dense middlegame mates
//! at 15 plies and beyond. Until this file existed, progress on that class was
//! unmeasurable, and several tuning decisions had been made against a ceiling
//! that had already been reached.
//!
//! Positions come from `matetrackpv.epd`, filtered to at least 16 pieces so
//! they are genuinely dense rather than endgames that happen to be deep. The
//! corpus holds 2,059 such positions with mates in 8 moves or more: 516 at
//! `#8`, 321 at `#9`, 269 at `#10`, 202 at `#11`, 140 at `#12`, thinning to 11
//! at `#22`. The cases here are a graded sample, chosen to solve fast enough
//! to be run, not to be representative of the hard end.
//!
//! Three rules carried over from `benchmark.rs`, for the same reasons:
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
//! One rule that is new here. **The table size is pinned** with
//! `with_memo_mb(MEMO_MB)` rather than left at the default. Node counts depend
//! on table size, so a suite that uses the default is invalidated every time
//! the default changes — which is exactly what `hashtable-sizing.md` is about
//! to do. Pinning costs nothing and makes these baselines survive it.

use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;
use std::time::Instant;

/// Table size these baselines were measured at, in megabytes.
///
/// Pinned deliberately; see the note at the top of this file. 256 MB is the
/// size `hashtable-sizing.md` measured as the right default, so this matches
/// what the engine will do in practice without depending on it.
const MEMO_MB: usize = 256;

/// One graded case.
///
/// `mate_moves` is the published solution length from the corpus, in moves, so
/// `plies` is `2 * mate_moves - 1`. `pieces` is recorded because density is
/// the property being sampled for, and a reader otherwise has to count them by
/// hand to see whether a case belongs here.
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
///
/// **Depth is graded by cost, not by mate length, because mate length turned
/// out to be a poor predictor of difficulty.** Screening 8 dense candidates at
/// each of `#8` through `#12` with a 20 s budget gave:
///
/// | mate length | proven within 20 s |
/// |---|---|
/// | `#8` | 3 of 8 |
/// | `#9` | 3 of 8 |
/// | `#10` | 6 of 8 |
/// | `#11` | 4 of 8 |
/// | `#12` | 7 of 8 |
///
/// The deepest group was the *easiest*. `m10-a` below proves a 19-ply mate in
/// 2,333 nodes, while five of eight `#8` positions were still unproven after
/// 20 s, and three dense `#8` positions elsewhere in the corpus survive 600 s
/// and 2.1 billion nodes. What drives cost is how forced the lines are, not
/// how long they run, so ordering this list by node count puts it on the axis
/// the search is actually optimised against. Mate length is kept as metadata.
///
/// Known limitation of the sample: filtering the corpus to at least 16 pieces
/// admits composed problems rather than practical middlegames — `m10-a` is a
/// constructed position with a dozen queens, and several others are
/// blocked-pawn studies. They are legitimate dense deep mates and fine for
/// measuring search cost, but this is not a sample of positions a game would
/// reach. If practical middlegame mates are wanted specifically, that needs a
/// different source; the deep end of `matetrackpv.epd` does not contain many.
const CASES: &[Case] = &[
    Case {
        name: "m10-a",
        fen: "1q2B2q/2q1B1q1/3qkq2/qrr1rRRQ/3QKQ2/2Q3Q1/1Q2n2Q/Q3n3 w - -",
        mate_moves: 10,
        pieces: 26,
        nodes: 2_333,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m12-a",
        fen: "5k2/p1p1pPpK/p3P1P1/6p1/8/p1p4P/P1P5/8 w - -",
        mate_moves: 12,
        pieces: 16,
        nodes: 70_667,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m10-b",
        fen: "7K/1p2p1p1/4P1Pk/1P4pP/2Bp2P1/p7/P2P4/8 w - -",
        mate_moves: 10,
        pieces: 16,
        nodes: 62_034,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m12-b",
        fen: "8/3P1p1p/1p3P1P/pPp5/k1P1p3/1pP5/1P2P3/K7 w - -",
        mate_moves: 12,
        pieces: 17,
        nodes: 257_208,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m8-a",
        fen: "1K6/8/8/8/Qp6/6p1/1pppppp1/1kqbbrrn w - -",
        mate_moves: 8,
        pieces: 17,
        nodes: 935_433,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m9-a",
        fen: "1K6/8/8/Q7/8/1p4p1/1pppppp1/1kqbbrrn w - -",
        mate_moves: 9,
        pieces: 17,
        nodes: 1_434_917,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m11-a",
        fen: "1n4br/5p1k/p4p1P/p1p2p1K/P1P2p1P/5P2/3N3P/8 w - -",
        mate_moves: 11,
        pieces: 19,
        nodes: 1_168_527,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 30.0,
    },
    Case {
        name: "m8-b",
        fen: "1K6/pp6/qrkBB3/pbP2P2/p1p5/P1P2P2/4P3/8 w - -",
        mate_moves: 8,
        pieces: 18,
        nodes: 6_733_010,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 60.0,
    },
    Case {
        name: "m11-b",
        fen: "8/1p1p1p2/3P1P2/PP3p2/p4P1p/2p2P1k/P1P3pB/6K1 w - -",
        mate_moves: 11,
        pieces: 19,
        nodes: 10_596_053,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 60.0,
    },
    Case {
        name: "m12-c",
        fen: "8/3p1p1p/3P1P1P/8/4B1p1/2p1p1P1/p1p1P1R1/kbK5 w - -",
        mate_moves: 12,
        pieces: 18,
        nodes: 11_712_567,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 60.0,
    },
    Case {
        name: "m8-c",
        fen: "1b2r3/2B2n2/k2P2b1/3n2Pp/3P3P/2P1qBK1/2Q1p3/8 w - -",
        mate_moves: 8,
        pieces: 18,
        nodes: 40_355_766,
        note: "8-byte slots, 2026-11-29 at 256 MB",
        budget_secs: 180.0,
    },
    Case {
        name: "m10-c",
        fen: "8/3p4/4p3/N5pr/3p4/pK3p2/rpp3b1/kqbn4 w - -",
        mate_moves: 10,
        pieces: 17,
        nodes: 19_578_400,
        note: "8-byte slots, 2026-11-29 at 256 MB",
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
/// `benchmark.rs` asserts per case and so stops at the first mismatch. That is
/// fine for five cases but wrong for a graded suite: after a deliberate search
/// change every baseline moves at once, and re-measuring them one failure at a
/// time would take as many runs as there are cases. Collecting first means one
/// run yields every new number.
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
/// measure_dense_deep`. This exists because the alternative is reading numbers
/// out of assertion failure messages, which invites transcription errors into
/// the one place they are hardest to notice.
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

/// One weighted-sort measurement for a single (fen, plies, budget_secs) triple.
fn run_weighted(fen: &str, plies: usize, budget_secs: f64) -> Outcome {
    let fen = normalise(fen).expect("valid FEN");
    let p = Position::new(fen, plies)
        .with_memo_mb(MEMO_MB)
        .with_time_budget(std::time::Duration::from_secs_f64(budget_secs))
        .with_weighted_defender_sort();
    let started = Instant::now();
    let distance = p.mate_distance();
    let elapsed = started.elapsed();
    let stats = p.stats();
    Outcome { nodes: stats.nodes, elapsed, truncated: p.was_truncated(), distance }
}

/// Measures every case with the weighted defender sort enabled, 3 reps.
///
/// Run with `cargo test --release --test dense_deep -- --ignored --nocapture
/// measure_weighted_defender`. Reports node counts and wall time for each case
/// vs the committed (unweighted) baseline, then proposes new baseline numbers.
/// Re-baseline all suites before the weighted sort can be committed.
#[test]
#[ignore]
fn measure_weighted_defender() {
    // Extra cases from benchmark.rs — not in CASES since they have their own suite.
    // `horizon_moves` sets the search depth to 2*horizon_moves-1 plies.
    // `has_mate` records the expected outcome: false means the position has no forced
    // mate within the horizon (the search proves absence, not presence).
    struct Extra { name: &'static str, fen: &'static str, horizon_moves: usize,
                   has_mate: bool, pieces: usize, baseline_nodes: u64, budget_secs: f64 }
    let extras: &[Extra] = &[
        // No forced mate within 11 plies — both runs return None.  The 450x node
        // reduction means we prove absence 450x faster, not that we find a mate faster.
        Extra { name: "tactical-11", fen: "1n6/1P2N1pP/2bq4/K6B/8/1r3N1k/p2R2p1/5Qr1 w - - 0 1",
                horizon_moves: 6, has_mate: false, pieces: 20,
                baseline_nodes: 12_312_332, budget_secs: 60.0 },
        Extra { name: "dense-13",    fen: "7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1",
                horizon_moves: 7, has_mate: true,  pieces: 20,
                baseline_nodes: 37_036_734, budget_secs: 60.0 },
    ];

    const REPS: usize = 3;
    println!("{:14} {:>3} {:>3}  {:>12}  {:>12}  {:>7}  {:>7}",
             "case", "#", "pcs", "base nodes", "wtd nodes", "nodes", "wall");

    for case in CASES {
        let base = run_case(case);
        let mut wtd_nodes = Vec::new();
        let mut wtd_wall = Vec::new();
        let mut wtd_dist = None;
        for _ in 0..REPS {
            let w = run_weighted(case.fen, case.plies(), case.budget_secs);
            if w.truncated { println!("  *** TRUNCATED {}", case.name); break; }
            wtd_nodes.push(w.nodes);
            wtd_wall.push(w.elapsed.as_secs_f64());
            wtd_dist = w.distance;
        }
        if wtd_nodes.is_empty() { continue; }
        let nodes = wtd_nodes[0]; // deterministic
        let wall_min = wtd_wall.iter().cloned().fold(f64::INFINITY, f64::min);
        let nr = nodes as f64 / base.nodes as f64;
        let wr = wall_min / base.elapsed.as_secs_f64();
        println!("{:14} {:>3} {:>3}  {:>12}  {:>12}  {:>6.3}x  {:>6.3}x",
                 case.name, case.mate_moves, case.pieces,
                 base.nodes, nodes, nr, wr);
        assert_eq!(
            wtd_dist, base.distance,
            "{}: weighted distance {:?} != base {:?}",
            case.name, wtd_dist, base.distance
        );
    }

    for e in extras {
        let fen_str = normalise(e.fen).expect("valid FEN");
        let base_w = {
            let p = Position::new(fen_str.clone(), 2 * e.horizon_moves - 1)
                .with_memo_mb(MEMO_MB)
                .with_time_budget(std::time::Duration::from_secs_f64(e.budget_secs));
            let s = Instant::now(); let d = p.mate_distance(); let el = s.elapsed();
            Outcome { nodes: p.stats().nodes, elapsed: el, truncated: p.was_truncated(), distance: d }
        };
        let mut wtd_nodes = Vec::new();
        let mut wtd_wall = Vec::new();
        let mut wtd_dist = None;
        for _ in 0..REPS {
            let w = run_weighted(e.fen, 2 * e.horizon_moves - 1, e.budget_secs);
            if w.truncated { println!("  *** TRUNCATED {}", e.name); break; }
            wtd_nodes.push(w.nodes);
            wtd_wall.push(w.elapsed.as_secs_f64());
            wtd_dist = w.distance;
        }
        if wtd_nodes.is_empty() { continue; }
        let nodes = wtd_nodes[0];
        let wall_min = wtd_wall.iter().cloned().fold(f64::INFINITY, f64::min);
        let nr = nodes as f64 / base_w.nodes as f64;
        let wr = wall_min / base_w.elapsed.as_secs_f64();
        println!("{:14} {:>3} {:>3}  {:>12}  {:>12}  {:>6.3}x  {:>6.3}x",
                 e.name, e.horizon_moves, e.pieces,
                 base_w.nodes, nodes, nr, wr);
        assert_eq!(
            wtd_dist, base_w.distance,
            "{}: weighted distance {:?} != base {:?}",
            e.name, wtd_dist, base_w.distance
        );
        // `has_mate` is the honest record of what this case proves. tactical-11
        // has no forced mate within its horizon, so its large speedup is a
        // faster proof of *absence* — a different claim from finding a mate
        // sooner, and one an earlier label obscured by implying a mate in 6.
        assert_eq!(
            base_w.distance.is_some(), e.has_mate,
            "{}: expected has_mate={} but the search returned {:?}",
            e.name, e.has_mate, base_w.distance
        );
        // Guards against silent drift of the figure this case is compared with.
        assert_eq!(
            base_w.nodes, e.baseline_nodes,
            "{}: unweighted node count {} != recorded baseline {}; re-baseline before trusting the ratio",
            e.name, base_w.nodes, e.baseline_nodes
        );
    }
}
