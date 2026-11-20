//! CLI runner for mate-track EPD files.
//!
//! Usage:
//!   cargo run --release --bin epd_suite -- <file> [--max-mate N] [--limit N] [--verbose]

use c4_e5_mate::mate_finder::epd::{parse_line, resolve_pv};
use c4_e5_mate::mate_finder::position::Position;
use std::path::PathBuf;
use std::time::Instant;

struct Options {
    file: PathBuf,
    max_mate: i32,
    limit: Option<usize>,
    verbose: bool,
}

fn usage() -> ! {
    eprintln!("usage: epd_suite <file> [--max-mate N] [--limit N] [--verbose]");
    std::process::exit(2);
}

fn parse_args() -> Options {
    let mut opts = Options {
        file: PathBuf::new(),
        max_mate: 4,
        limit: None,
        verbose: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--max-mate" => {
                let v = args.next().unwrap_or_else(|| usage());
                opts.max_mate = v.parse().unwrap_or_else(|_| {
                    eprintln!("invalid --max-mate: {}", v);
                    std::process::exit(2);
                });
            }
            "--limit" => {
                let v = args.next().unwrap_or_else(|| usage());
                opts.limit = Some(v.parse().unwrap_or_else(|_| {
                    eprintln!("invalid --limit: {}", v);
                    std::process::exit(2);
                }));
            }
            "--verbose" => opts.verbose = true,
            s if s.starts_with('-') => {
                eprintln!("unknown option: {}", s);
                usage();
            }
            s => {
                if opts.file.as_os_str().is_empty() {
                    opts.file = PathBuf::from(s);
                } else {
                    eprintln!("unexpected argument: {}", s);
                    usage();
                }
            }
        }
    }
    if opts.file.as_os_str().is_empty() {
        usage();
    }
    opts
}

/// Read the file and parse each line, skipping and counting bad lines instead
/// of aborting on the first one.
fn parse_lenient(path: &PathBuf) -> (Vec<c4_e5_mate::mate_finder::epd::EpdEntry>, usize) {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("cannot read {}: {}", path.display(), e);
            std::process::exit(1);
        }
    };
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
    (entries, parse_errors)
}

fn main() {
    let opts = parse_args();

    let (entries, parse_errors) = parse_lenient(&opts.file);

    let mut solved = 0usize;
    let mut failed = 0usize;
    let mut skipped_deep = 0usize;
    let mut unsupported_negative = 0usize;
    let mut no_bm = 0usize;
    let mut pv_unresolved = 0usize;
    let mut attempted = 0usize;
    let started = Instant::now();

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
        // Synchronous search: at most one search is ever in flight, so peak
        // memory is one position's memo. Work is bounded by --max-mate and
        // --limit.
        let position = Position::new(entry.fen.clone(), max_ply);
        let lines = position.get_solutions();
        let rendered: Vec<String> = lines.0.iter().map(|l| l.to_string()).collect();
        if rendered.is_empty() {
            failed += 1;
            println!("failed: no line found for {} #{}", entry.fen, mate_in);
            continue;
        }
        let longest = rendered
            .iter()
            .map(|l| l.matches(", ").count() + 1)
            .max()
            .unwrap();
        let shortest = rendered
            .iter()
            .map(|l| l.matches(", ").count() + 1)
            .min()
            .unwrap();
        let distance_ok = longest == 2 * n - 1;
        // Compare moves, not strings: EPD writes castling as `e1g1` while the
        // engine renders it as king-takes-own-rook (`e1h1`).
        let pv_ok = if entry.pv.is_empty() {
            true
        } else {
            match resolve_pv(&entry.fen, &entry.pv) {
                None => {
                    pv_unresolved += 1;
                    println!("pv_unresolved: {} #{}", entry.fen, mate_in);
                    println!("  pv:      {}", entry.pv.join(" "));
                    continue;
                }
                Some(expected) => lines
                    .0
                    .iter()
                    .filter_map(|l| l.0.as_ref())
                    .any(|line| line == &expected),
            }
        };
        if distance_ok && pv_ok {
            solved += 1;
            if opts.verbose {
                println!("solved:  {} #{}", entry.fen, mate_in);
            }
        } else {
            failed += 1;
            println!("failed: {} #{}", entry.fen, mate_in);
            println!("  pv:      {}", entry.pv.join(" "));
            println!(
                "  longest: {}  shortest: {}  expected: {}",
                longest,
                shortest,
                2 * n - 1
            );
        }
    }

    let elapsed = started.elapsed();
    println!(
        "solved: {}  failed: {}  skipped_deep: {}  unsupported_negative: {}  no_bm: {}  pv_unresolved: {}  parse_errors: {}",
        solved, failed, skipped_deep, unsupported_negative, no_bm, pv_unresolved, parse_errors
    );
    println!("elapsed: {:?}", elapsed);
    if failed > 0 {
        std::process::exit(1);
    }
}
