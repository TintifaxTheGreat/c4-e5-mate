//! The `--epd` mode: run the mate-track verification loop over EPD records
//! and print a summary.

use crate::cmd::args::EpdOptions;
use c4_e5_mate::mate_finder::epd::{parse_line, resolve_pv, EpdEntry};
use c4_e5_mate::mate_finder::position::Position;
use std::time;

pub(crate) fn run_epd_mode(opts: &EpdOptions) {
    let (entries, parse_errors) = parse_lenient(&opts.content);

    let mut solved = 0usize;
    let mut failed = 0usize;
    let mut truncated = 0usize;
    let mut skipped_deep = 0usize;
    let mut unsupported_negative = 0usize;
    let mut no_bm = 0usize;
    let mut pv_unresolved = 0usize;
    let mut attempted = 0usize;
    let mut total_nodes = 0u64;
    let started = time::Instant::now();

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
            if attempted >= limit {
                break;
            }
        }
        attempted += 1;
        let n = mate_in as usize;
        let max_ply = 2 * n - 1;
        let position = Position::new(entry.fen.clone(), max_ply);
        let position = match opts.max_time {
            Some(secs) => position.with_time_budget(std::time::Duration::from_secs_f64(secs)),
            None => position,
        };
        let expected = 2 * n - 1;
        let (distance, pv_ok) = if entry.pv.is_empty() {
            (position.mate_distance(), true)
        } else {
            match resolve_pv(&entry.fen, &entry.pv) {
                None => {
                    pv_unresolved += 1;
                    println!("pv_unresolved: {} #{}", entry.fen, mate_in);
                    println!("  pv:      {}", entry.pv.join(" "));
                    continue;
                }
                Some(resolved) => position.check_line(&resolved),
            }
        };
        // The node total is work done, not work that produced an answer, so it
        // includes failed and truncated positions. It is deterministic where
        // wall time is not, so it is the figure a corpus regression gate can
        // assert on.
        total_nodes += position.stats().nodes;
        // A truncated position produced no answer, so it is neither solved nor
        // failed: absence of evidence is not evidence of absence. The three
        // counters (solved, failed, truncated) together account for every
        // attempted entry that was not pv_unresolved.
        if position.was_truncated() {
            truncated += 1;
            continue;
        }
        let distance_ok = distance == Some(expected);
        if distance_ok && pv_ok {
            solved += 1;
            if opts.verbose {
                println!("solved:  {} #{}", entry.fen, mate_in);
            }
        } else {
            failed += 1;
            println!("failed: {} #{}", entry.fen, mate_in);
            println!("  pv:      {}", entry.pv.join(" "));
            println!("  distance: {:?}  expected: {}", distance, expected);
        }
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
