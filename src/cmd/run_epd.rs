//! The `--epd` mode: run the mate-track verification loop over EPD records
//! and print a summary.

use crate::cmd::args::EpdOptions;
use c4_e5_mate::mate_finder::epd::{parse_line, resolve_pv, EpdEntry};
use c4_e5_mate::mate_finder::memo::default_memo_mb;
use c4_e5_mate::mate_finder::position::{Position, PositionCache};
use std::time;

struct WorkItem<'a> {
    entry: &'a EpdEntry,
    n: usize,
}

struct EntryResult {
    lines: Vec<String>,
    solved: bool,
    failed: bool,
    truncated: bool,
    pv_unresolved: bool,
    nodes: u64,
}

/// Creates a fresh cache for one worker thread. The budget is divided by
/// `threads` so that all workers together stay within the user's total grant.
/// Concurrently faulting many large tables causes kernel huge-page contention
/// that more than offsets the parallelism gain (measured: 8 × 256 MB → 10 s
/// sys time, 8 × 32 MB → 0.19 s sys time, identical nodes both ways).
fn make_cache(opts: &EpdOptions, threads: usize) -> PositionCache {
    // Any valid FEN works — memo_for() depends only on memo_mb, not the board.
    let pos = Position::new("4k3/8/8/8/8/8/8/3RK3 w - - 0 1".to_owned(), 1);
    let total_mb = opts.memo_mb.unwrap_or_else(default_memo_mb);
    let per_worker_mb = (total_mb / threads).max(1);
    pos.with_memo_mb(per_worker_mb).new_cache()
}

fn process_entry(item: &WorkItem<'_>, opts: &EpdOptions, cache: &PositionCache) -> EntryResult {
    let entry = item.entry;
    let n = item.n;
    let max_ply = 2 * n - 1;
    let position = build_position(&entry.fen, max_ply, opts);

    if !entry.pv.is_empty() {
        match resolve_pv(&entry.fen, &entry.pv) {
            None => {
                return EntryResult {
                    lines: vec![
                        format!("pv_unresolved: {} #{}", entry.fen, n),
                        format!("  pv:      {}", entry.pv.join(" ")),
                    ],
                    solved: false,
                    failed: false,
                    truncated: false,
                    pv_unresolved: true,
                    nodes: 0,
                };
            }
            Some(resolved) => {
                let (distance, pv_ok) = position.check_line_cached(&resolved, cache);
                let nodes = position.stats().nodes;
                return finish_entry(entry, n, distance, pv_ok, nodes, opts, &position);
            }
        }
    }

    let distance = position.mate_distance_cached(cache);
    let nodes = position.stats().nodes;
    finish_entry(entry, n, distance, true, nodes, opts, &position)
}

fn build_position(fen: &str, max_ply: usize, opts: &EpdOptions) -> Position {
    let position = Position::new(fen.to_owned(), max_ply);
    let position = match opts.memo_mb {
        Some(mb) => position.with_memo_mb(mb),
        None => position,
    };
    match opts.max_time {
        Some(secs) => position.with_time_budget(std::time::Duration::from_secs_f64(secs)),
        None => position,
    }
}

fn finish_entry(
    entry: &EpdEntry,
    n: usize,
    distance: Option<usize>,
    pv_ok: bool,
    nodes: u64,
    opts: &EpdOptions,
    position: &Position,
) -> EntryResult {
    if position.was_truncated() {
        return EntryResult {
            lines: Vec::new(),
            solved: false,
            failed: false,
            truncated: true,
            pv_unresolved: false,
            nodes,
        };
    }
    let expected = 2 * n - 1;
    let distance_ok = distance == Some(expected);
    if distance_ok && pv_ok {
        let lines = if opts.verbose {
            vec![format!("solved:  {} #{}", entry.fen, n)]
        } else {
            Vec::new()
        };
        EntryResult {
            lines,
            solved: true,
            failed: false,
            truncated: false,
            pv_unresolved: false,
            nodes,
        }
    } else {
        EntryResult {
            lines: vec![
                format!("failed: {} #{}", entry.fen, n),
                format!("  pv:      {}", entry.pv.join(" ")),
                format!("  distance: {:?}  expected: {}", distance, expected),
            ],
            solved: false,
            failed: true,
            truncated: false,
            pv_unresolved: false,
            nodes,
        }
    }
}

pub(crate) fn run_epd_mode(opts: &EpdOptions) {
    let (entries, parse_errors) = parse_lenient(&opts.content);

    // Phase 1: filter entries in input order, collecting skip counters.
    let mut no_bm = 0usize;
    let mut unsupported_negative = 0usize;
    let mut skipped_deep = 0usize;
    let mut work: Vec<WorkItem<'_>> = Vec::new();

    for entry in &entries {
        let Some(mate_in) = entry.mate_in else {
            no_bm += 1;
            continue;
        };
        if mate_in < 0 {
            unsupported_negative += 1;
            continue;
        }
        if mate_in > opts.max_mate {
            skipped_deep += 1;
            continue;
        }
        if let Some(limit) = opts.limit {
            if work.len() >= limit {
                break;
            }
        }
        work.push(WorkItem { entry, n: mate_in as usize });
    }

    let started = time::Instant::now();

    // Phase 2: process positions in input order.
    // Each worker reuses one cache for all positions it handles — reuse is
    // sound because table entries are proven facts keyed by Zobrist hash.
    // With N workers, up to N caches are live concurrently, so the address-
    // space reservation is N * memo_mb; resident memory is far less because
    // alloc_zeroed + MADV_HUGEPAGE only faults pages actually touched.
    let results: Vec<EntryResult> = if opts.threads <= 1 {
        let cache = make_cache(opts, 1);
        work.iter().map(|item| process_entry(item, opts, &cache)).collect()
    } else {
        use rayon::prelude::*;
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(opts.threads)
            .build()
            .expect("failed to build rayon thread pool");
        let threads = opts.threads;
        pool.install(|| {
            work.par_iter()
                .map_init(
                    || make_cache(opts, threads),
                    |cache, item| process_entry(item, opts, cache),
                )
                .collect()
        })
    };

    // Phase 3: emit output in input order, then aggregate counters.
    let mut solved = 0usize;
    let mut failed = 0usize;
    let mut truncated = 0usize;
    let mut pv_unresolved = 0usize;
    let mut total_nodes = 0u64;

    for result in results {
        for line in &result.lines {
            println!("{}", line);
        }
        if result.solved       { solved += 1; }
        if result.failed       { failed += 1; }
        if result.truncated    { truncated += 1; }
        if result.pv_unresolved { pv_unresolved += 1; }
        total_nodes += result.nodes;
    }

    let elapsed = started.elapsed();
    let nps = total_nodes as f64 / elapsed.as_secs_f64();
    println!(
        "solved: {}  failed: {}  truncated: {}  skipped_deep: {}  unsupported_negative: {}  no_bm: {}  pv_unresolved: {}  parse_errors: {}  nodes: {}  nps: {}",
        solved, failed, truncated, skipped_deep, unsupported_negative, no_bm, pv_unresolved, parse_errors, total_nodes, nps as u64
    );
    println!("elapsed: {:?}", elapsed);
    if failed > 0 || (solved == 0 && parse_errors > 0) {
        std::process::exit(1);
    }
}

fn parse_lenient(content: &str) -> (Vec<EpdEntry>, usize) {
    let mut entries = Vec::new();
    let mut parse_errors = 0usize;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        match parse_line(trimmed) {
            Ok(entry) => entries.push(entry),
            Err(e) => {
                parse_errors += 1;
                eprintln!("{}: {}", e, trimmed);
            }
        }
    }
    if entries.is_empty() && parse_errors > 0 {
        eprintln!("hint: use @FILE to read an EPD file, e.g. --epd @suite.epd");
    }
    (entries, parse_errors)
}
