//! A broad, randomly-sampled evaluation suite for ordering and pruning changes.
//!
//! `dense_deep.rs` asserts exact node counts on hand-picked, survivorship-biased
//! cases. This tier samples an external corpus at runtime and asserts only
//! proven distances, reporting nodes. It is budget-bound, not node-bound.
//!
//! The corpus is deliberately **not** vendored, not even as copied positions:
//! the suites this samples are published under the GPL while this crate is MIT.
//! Reading it from a path at run time keeps the licences from mixing, and has
//! the side benefit that the sample is regenerated from a seed on every run
//! rather than cached somewhere that can go stale.

use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::{Duration, Instant};

/// Default shuffle seed for sample selection; override with `C4E5_EVAL_SEED`.
///
/// The seed is recorded in the output so a run can be reproduced exactly.
const EVAL_SEED: u64 = 20261204;

/// Default sample size; override with `C4E5_EVAL_COUNT`.
///
/// A larger value is useful for a wider sweep without editing this file.
const EVAL_COUNT: usize = 24;

/// Table size pinned for every search, in megabytes.
const MEMO_MB: usize = 256;

/// Per-position wall-clock budget in seconds.
const BUDGET_SECS: u64 = 10;

/// One candidate parsed from the corpus.
struct Candidate {
    fen: String,
    mate_moves: usize,
    pieces: usize,
}

/// The selected sample together with the size of the pool it came from.
struct Sample {
    candidates: usize,
    seed: u64,
    chosen: Vec<Candidate>,
}

/// One search result, including the counters needed for the report.
struct Outcome {
    nodes: u64,
    elapsed: Duration,
    truncated: bool,
    distance: Option<usize>,
}

/// Reads a value from `name`, falling back when it is unset or unparseable.
fn env_override<T: FromStr>(name: &str, fallback: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}

/// Advances a splitmix64 state and returns one output word.
///
/// Used only to shuffle the sample reproducibly; it is not meant for
/// statistical quality. The fixed seed keeps selection independent of the
/// environment and of file iteration order.
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Shuffles `items` in place with a Fisher-Yates pass over splitmix64.
fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut state = seed;
    for i in (1..items.len()).rev() {
        let j = (splitmix64(&mut state) % (i as u64 + 1)) as usize;
        items.swap(i, j);
    }
}

/// Parses one `FEN bm #N;` line, returning `None` when it does not fit.
///
/// Negative `N` is skipped because it marks a position where the side to move
/// is the one being mated, which this engine does not prove.
fn parse_line(line: &str) -> Option<Candidate> {
    let (fen, rest) = line.split_once(" bm #")?;
    let n: i64 = rest.split(';').next()?.trim().parse().ok()?;
    if n < 0 {
        return None;
    }
    let fen = fen.trim();
    let placement = fen.split_whitespace().next()?;
    let pieces = placement
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .count();
    Some(Candidate {
        fen: fen.to_string(),
        mate_moves: n as usize,
        pieces,
    })
}

/// Loads, filters, shuffles and truncates the corpus sample.
///
/// Returns `None` and prints a `SKIP:` line when the corpus is absent, so the
/// suite never fails for a missing input — which is the normal state on a
/// machine that has not been given a corpus.
///
/// Set `C4E5_EVAL_EPD` to an EPD file whose lines read `FEN bm #N;`, where `N`
/// is the mate length in moves and a negative `N` means the side to move is the
/// one being mated.
fn load_sample() -> Option<Sample> {
    let path = match std::env::var_os("C4E5_EVAL_EPD") {
        Some(value) => PathBuf::from(value),
        None => {
            println!(
                "SKIP: C4E5_EVAL_EPD is unset; set it to an EPD file whose \
                 lines read `FEN bm #N;`"
            );
            return None;
        }
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            println!(
                "SKIP: cannot read C4E5_EVAL_EPD={}: {}",
                path.display(),
                error
            );
            return None;
        }
    };
    let mut candidates: Vec<Candidate> = text
        .lines()
        .filter_map(parse_line)
        .filter(|c| c.pieces >= 16 && (8..=14).contains(&c.mate_moves))
        .collect();
    let total = candidates.len();
    let seed = env_override("C4E5_EVAL_SEED", EVAL_SEED);
    let count = env_override("C4E5_EVAL_COUNT", EVAL_COUNT);
    shuffle(&mut candidates, seed);
    candidates.truncate(count);
    Some(Sample {
        candidates: total,
        seed,
        chosen: candidates,
    })
}

/// Searches one candidate and snapshots its counters.
fn run_candidate(candidate: &Candidate) -> Outcome {
    let fen = normalise(&candidate.fen).expect("corpus FEN should normalise");
    let plies = 2 * candidate.mate_moves - 1;
    let position = Position::new(fen, plies)
        .with_memo_mb(MEMO_MB)
        .with_time_budget(Duration::from_secs(BUDGET_SECS));
    let started = Instant::now();
    let distance = position.mate_distance();
    let elapsed = started.elapsed();
    let stats = position.stats();
    Outcome {
        nodes: stats.nodes,
        elapsed,
        truncated: position.was_truncated(),
        distance,
    }
}

/// Returns the median of `values`, or `None` when it is empty.
fn median(values: &mut [u64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] as f64 + values[mid] as f64) / 2.0
    } else {
        values[mid] as f64
    })
}

/// Prints the per-position table header.
fn header() {
    println!(
        "{:>2} {:>4} {:>4} {:>14} {:>9}  status",
        "#", "mate", "pcs", "nodes", "wall"
    );
}

/// Runs the sample, asserts every proven distance, and prints the table.
///
/// A timeout is expected and is not a failure. A proven distance that differs
/// from the corpus, or a completed search that finds no mate, is a bug.
#[test]
#[ignore]
fn ordering_eval() {
    let Some(sample) = load_sample() else {
        return;
    };
    if sample.chosen.is_empty() {
        println!("SKIP: no candidates matched the filter");
        return;
    }
    println!(
        "sample: {} of {} candidates, seed {}",
        sample.chosen.len(),
        sample.candidates,
        sample.seed
    );
    header();
    let mut problems: Vec<String> = Vec::new();
    let mut solved_nodes: Vec<u64> = Vec::new();
    let mut solved = 0usize;
    for (index, candidate) in sample.chosen.iter().enumerate() {
        let outcome = run_candidate(candidate);
        let expected = 2 * candidate.mate_moves - 1;
        let status = match outcome.distance {
            Some(distance) => {
                solved += 1;
                solved_nodes.push(outcome.nodes);
                if distance != expected {
                    problems.push(format!(
                        "#{}: proved mate in {} plies, but the corpus says {} ({} moves)",
                        index + 1,
                        distance,
                        expected,
                        candidate.mate_moves
                    ));
                }
                "solved"
            }
            None if outcome.truncated => "timeout",
            None => {
                problems.push(format!(
                    "#{}: completed without proving the corpus mate in {} plies",
                    index + 1,
                    expected
                ));
                "no proof"
            }
        };
        println!(
            "{:>2} {:>4} {:>4} {:>14} {:>7.3} s  {}",
            index + 1,
            candidate.mate_moves,
            candidate.pieces,
            outcome.nodes,
            outcome.elapsed.as_secs_f64(),
            status
        );
    }
    let total = sample.chosen.len();
    let percentage = 100.0 * solved as f64 / total as f64;
    let median_text = match median(&mut solved_nodes) {
        Some(value) => format!("{:.1}", value),
        None => "n/a".to_string(),
    };
    println!();
    println!(
        "aggregate: solved {}/{} ({:.1}%), timed out {}, median nodes among solved {}",
        solved,
        total,
        percentage,
        total - solved,
        median_text
    );
    assert!(
        problems.is_empty(),
        "{} problem(s):\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}

/// Prints the deterministic sample without searching, for a cheap dry run.
#[test]
#[ignore]
fn list_ordering_eval() {
    let Some(sample) = load_sample() else {
        return;
    };
    println!(
        "sample: {} of {} candidates, seed {}",
        sample.chosen.len(),
        sample.candidates,
        sample.seed
    );
    for (index, candidate) in sample.chosen.iter().enumerate() {
        println!(
            "{:>2}  mate {:>2}  pieces {:>2}",
            index + 1,
            candidate.mate_moves,
            candidate.pieces
        );
    }
}
