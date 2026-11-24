//! CLI front end with two mutually exclusive input modes.
//!
//! `--fen FEN` solves one position and writes the solution in the chosen
//! format, defaulting to `best`: the mate distance followed by every root move
//! that achieves it. `--epd EPD` runs the mate-track verification loop over EPD
//! records and prints a summary. A bare argument is a value; a value
//! prefixed with `@` is read from a file.
//!
//! Every format writes to standard output unless `--out FILE` redirects it, so
//! progress and summary reporting moves to standard error whenever standard
//! output is carrying the solution.

use crate::cmd::progress::Progress;
use c4_e5_mate::mate_finder::constants::DEFAULT_MAX_PLY;
use c4_e5_mate::mate_finder::epd::{parse_line, resolve_pv, EpdEntry};
use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::output::{write_dot_graph, write_pgn};
use c4_e5_mate::mate_finder::position::{Position, ProgressEvent};
use cozy_chess::util;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::time;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Best,
    Lines,
    Pgn,
    Dot,
}

enum Destination {
    File(PathBuf),
    Stdout,
}

struct FenOptions {
    fen: String,
    max_ply: usize,
    format: Format,
    out: Option<PathBuf>,
    no_progress: bool,
    stats: bool,
    min_cache_horizon: usize,
    no_check_gen: bool,
}

struct EpdOptions {
    content: String,
    max_mate: i32,
    limit: Option<usize>,
    verbose: bool,
}

fn usage() -> ! {
    eprintln!(
        "usage: c4-e5-mate --fen FEN|@FILE [--max-ply N] [--format best|lines|pgn|dot] [--out FILE] [--no-progress] [--stats] [--min-cache-horizon N] [--no-check-gen]"
    );
    eprintln!("       c4-e5-mate --epd EPD|@FILE [--max-mate N] [--limit N] [--verbose]");
    std::process::exit(2);
}

fn resolve_value(raw: &str, trim: bool) -> Result<String, String> {
    if let Some(path) = raw.strip_prefix('@') {
        let content =
            std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path, e))?;
        Ok(if trim {
            content.trim().to_string()
        } else {
            content
        })
    } else {
        Ok(raw.to_string())
    }
}

fn parse_args() -> Result<Box<dyn FnOnce()>, String> {
    let mut fen: Option<String> = None;
    let mut max_ply: Option<usize> = None;
    let mut format: Option<Format> = None;
    let mut out: Option<PathBuf> = None;
    let mut no_progress = false;
    let mut stats = false;
    let mut min_cache_horizon: Option<usize> = None;
    let mut no_check_gen = false;
    let mut epd_file: Option<String> = None;
    let mut max_mate: Option<i32> = None;
    let mut limit: Option<usize> = None;
    let mut verbose = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fen" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --fen".to_string())?;
                if epd_file.is_some() {
                    return Err("--fen and --epd are mutually exclusive".to_string());
                }
                let raw = resolve_value(&value, true)?;
                fen = Some(normalise(&raw).map_err(|e| e.reason)?);
            }
            "--max-ply" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --max-ply".to_string())?;
                if epd_file.is_some() {
                    return Err("--max-ply belongs to --fen mode, not --epd mode".to_string());
                }
                max_ply = Some(
                    value
                        .parse()
                        .map_err(|_| format!("invalid --max-ply: {}", value))?,
                );
            }
            "--format" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --format".to_string())?;
                if epd_file.is_some() {
                    return Err("--format belongs to --fen mode, not --epd mode".to_string());
                }
                format = Some(match value.as_str() {
                    "best" => Format::Best,
                    "lines" => Format::Lines,
                    "pgn" => Format::Pgn,
                    "dot" => Format::Dot,
                    _ => return Err(format!("invalid --format: {}", value)),
                });
            }
            "--out" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --out".to_string())?;
                if epd_file.is_some() {
                    return Err("--out belongs to --fen mode, not --epd mode".to_string());
                }
                out = Some(PathBuf::from(value));
            }
            "--no-progress" => {
                if epd_file.is_some() {
                    return Err("--no-progress belongs to --fen mode, not --epd mode".to_string());
                }
                no_progress = true;
            }
            "--stats" => {
                if epd_file.is_some() {
                    return Err("--stats belongs to --fen mode, not --epd mode".to_string());
                }
                stats = true;
            }
            "--min-cache-horizon" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --min-cache-horizon".to_string())?;
                if epd_file.is_some() {
                    return Err(
                        "--min-cache-horizon belongs to --fen mode, not --epd mode".to_string()
                    );
                }
                min_cache_horizon = Some(
                    value
                        .parse()
                        .map_err(|_| format!("invalid --min-cache-horizon: {}", value))?,
                );
            }
            "--no-check-gen" => {
                if epd_file.is_some() {
                    return Err("--no-check-gen belongs to --fen mode, not --epd mode".to_string());
                }
                no_check_gen = true;
            }
            "--epd" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --epd".to_string())?;
                if fen.is_some() {
                    return Err("--fen and --epd are mutually exclusive".to_string());
                }
                epd_file = Some(resolve_value(&value, false)?);
            }
            "--max-mate" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --max-mate".to_string())?;
                if fen.is_some() {
                    return Err("--max-mate belongs to --epd mode, not --fen mode".to_string());
                }
                max_mate = Some(
                    value
                        .parse()
                        .map_err(|_| format!("invalid --max-mate: {}", value))?,
                );
            }
            "--limit" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --limit".to_string())?;
                if fen.is_some() {
                    return Err("--limit belongs to --epd mode, not --fen mode".to_string());
                }
                limit = Some(
                    value
                        .parse()
                        .map_err(|_| format!("invalid --limit: {}", value))?,
                );
            }
            "--verbose" => {
                if fen.is_some() {
                    return Err("--verbose belongs to --epd mode, not --fen mode".to_string());
                }
                verbose = true;
            }
            unknown => {
                return Err(format!("unknown option: {}", unknown));
            }
        }
    }

    match (fen, epd_file) {
        (Some(f), None) => Ok(Box::new(move || {
            let opts = FenOptions {
                fen: f,
                max_ply: max_ply.unwrap_or(DEFAULT_MAX_PLY),
                format: format.unwrap_or(Format::Best),
                out,
                no_progress,
                stats,
                min_cache_horizon: min_cache_horizon.unwrap_or(1),
                no_check_gen,
            };
            run_fen_mode(&opts);
        })),
        (None, Some(content)) => Ok(Box::new(move || {
            let opts = EpdOptions {
                content,
                max_mate: max_mate.unwrap_or(4),
                limit,
                verbose,
            };
            run_epd_mode(&opts);
        })),
        (None, None) => Err("either --fen or --epd is required".to_string()),
        (Some(_), Some(_)) => unreachable!(),
    }
}

/// Resolves where the solution is written: the path given to `--out`, or
/// standard output when the flag is absent. `--out -` names standard output
/// explicitly, so scripts that pass it keep working.
fn destination_of(out: &Option<PathBuf>) -> Destination {
    match out {
        Some(path) if path.to_str() == Some("-") => Destination::Stdout,
        Some(path) => Destination::File(path.clone()),
        None => Destination::Stdout,
    }
}

/// Opens the solution sink and returns it with a label naming it for the
/// summary line.
fn open_destination(destination: &Destination) -> (Box<dyn Write>, String) {
    match destination {
        Destination::File(path) => (
            Box::new(BufWriter::new(File::create(path).unwrap_or_else(|error| {
                eprintln!("cannot create {}: {}", path.display(), error);
                std::process::exit(1);
            }))),
            path.display().to_string(),
        ),
        Destination::Stdout => (Box::new(BufWriter::new(io::stdout())), "-".to_string()),
    }
}

/// Builds the progress bar for a search, disabled if the user asked for that.
fn progress_for(opts: &FenOptions) -> Progress {
    let mut progress = Progress::new("Finding mate positions", opts.max_ply, time::Instant::now());
    if opts.no_progress {
        progress.disable();
    }
    progress
}

fn print_stats(position: &Position) {
    eprintln!(
        "stats: nodes={} probes={} exact_hits={} failed_hits={} misses={} inserts={} insert_skips={} peak_entries={}",
        position.nodes.get(),
        position.probes.get(),
        position.exact_hits.get(),
        position.failed_hits.get(),
        position.misses.get(),
        position.inserts.get(),
        position.insert_skips.get(),
        position.peak_entries.get(),
    );
}

/// Reports the forced-mate distance once, then every root move that achieves
/// it, one per line in standard algebraic notation.
///
/// The distance is a property of the position rather than of any one move:
/// every move listed mates in the same minimum number of moves, so repeating
/// it per move would be noise.
fn run_best_mode(opts: &FenOptions) {
    let destination = destination_of(&opts.out);
    let position = Position::new(opts.fen.clone(), opts.max_ply)
        .with_min_cache_horizon(opts.min_cache_horizon)
        .with_check_gen(!opts.no_check_gen);
    let mut progress = progress_for(opts);

    let found = position.best_moves_with_progress(|event| match event {
        ProgressEvent::DepthStarted { depth, .. } => progress.depth_started(depth),
        ProgressEvent::DepthFinished { depth, elapsed } => progress.depth_finished(depth, elapsed),
    });

    progress.finish();

    if opts.stats {
        print_stats(&position);
    }

    let (mut out, _label) = open_destination(&destination);
    match found {
        Some((plies, moves)) => {
            writeln!(out, "mate in {}", plies.div_ceil(2)).expect("Cannot write output.");
            for mv in &moves {
                writeln!(out, "{}", util::display_san_move(&position.board, *mv))
                    .expect("Cannot write output.");
            }
        }
        None => {
            writeln!(out, "no forced mate within {} plies", position.max_ply)
                .expect("Cannot write output.");
        }
    }
    out.flush().expect("Cannot flush output.");
}

fn run_fen_mode(opts: &FenOptions) {
    if opts.format == Format::Best {
        run_best_mode(opts);
        return;
    }

    let destination = destination_of(&opts.out);
    let to_stdout = matches!(destination, Destination::Stdout);
    let time_start = time::Instant::now();
    let position = Position::new(opts.fen.clone(), opts.max_ply)
        .with_min_cache_horizon(opts.min_cache_horizon)
        .with_check_gen(!opts.no_check_gen);

    let mut progress = progress_for(opts);

    position.mate_distance_with_progress(|event| match event {
        ProgressEvent::DepthStarted { depth, .. } => progress.depth_started(depth),
        ProgressEvent::DepthFinished { depth, elapsed } => progress.depth_finished(depth, elapsed),
    });

    progress.finish();

    if opts.stats {
        print_stats(&position);
    }

    let (mut out, label) = open_destination(&destination);

    let write_start = time::Instant::now();
    let mut count: Option<u64> = None;
    let result = match opts.format {
        Format::Best => unreachable!("handled by run_best_mode"),
        Format::Lines => {
            let mut written = 0u64;
            let mut last_report = time::Instant::now();
            position.for_each_solution(|moves| {
                let line = moves
                    .iter()
                    .map(|m| m.to_string())
                    .collect::<Vec<String>>()
                    .join(", ");
                writeln!(out, "{}", line).expect("Cannot write output.");
                written += 1;
                let now = time::Instant::now();
                if now.duration_since(last_report) >= time::Duration::from_millis(500) {
                    report_write_progress(to_stdout, written, write_start);
                    last_report = now;
                }
            });
            count = Some(written);
            Ok(())
        }
        Format::Pgn => {
            let mut written = 0u64;
            let result = write_pgn(
                &position,
                &mut CountingWriter {
                    inner: &mut out,
                    count: &mut written,
                },
            );
            result.map(|()| {
                count = Some(written);
            })
        }
        Format::Dot => match position.solution_graph() {
            Some(graph) => write_dot_graph(&mut out, &graph),
            None => Err(std::io::Error::other("no forced mate")),
        },
    };
    if let Err(error) = result {
        eprintln!("cannot write output: {}", error);
        std::process::exit(1);
    }

    out.flush().expect("Cannot flush output.");
    let elapsed = time_start.elapsed();
    report_summary(to_stdout, elapsed, count, &label);
}

struct CountingWriter<'a> {
    inner: &'a mut dyn Write,
    count: &'a mut u64,
}

impl Write for CountingWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        *self.count += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn report_write_progress(to_stdout: bool, count: u64, start: time::Instant) {
    let elapsed = start.elapsed();
    let secs = elapsed.as_secs_f64().max(1e-9);
    let rate = count as f64 / secs;
    let bytes = count * 8;
    let line = format!(
        "Writing lines  {}  {:.1} MB  {:.0} lines/s  elapsed {:.0} s",
        format_count(count),
        bytes as f64 / 1_000_000.0,
        rate,
        secs
    );
    if to_stdout {
        eprintln!("{}", line);
    } else {
        println!("{}", line);
    }
}

fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.chars().rev().collect()
}

fn report_summary(to_stdout: bool, elapsed: time::Duration, count: Option<u64>, label: &str) {
    let summary = match count {
        Some(count) => format!(
            "Elapsed time: {:?}\nMate lines written to {}: {}",
            elapsed,
            label,
            format_count(count)
        ),
        None => format!("Elapsed time: {:?}", elapsed),
    };
    if to_stdout {
        eprintln!("{}", summary);
    } else {
        println!("{}", summary);
    }
}

fn run_epd_mode(opts: &EpdOptions) {
    let (entries, parse_errors) = parse_lenient(&opts.content);

    let mut solved = 0usize;
    let mut failed = 0usize;
    let mut skipped_deep = 0usize;
    let mut unsupported_negative = 0usize;
    let mut no_bm = 0usize;
    let mut pv_unresolved = 0usize;
    let mut attempted = 0usize;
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
    println!(
        "solved: {}  failed: {}  skipped_deep: {}  unsupported_negative: {}  no_bm: {}  pv_unresolved: {}  parse_errors: {}",
        solved, failed, skipped_deep, unsupported_negative, no_bm, pv_unresolved, parse_errors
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

pub fn execute() {
    match parse_args() {
        Ok(run) => run(),
        Err(msg) => {
            eprintln!("{}", msg);
            usage();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_bare_returns_input() {
        assert_eq!(
            resolve_value("8/8/8/8/8/8/8/4k3 w - - 0 1", true).unwrap(),
            "8/8/8/8/8/8/8/4k3 w - - 0 1"
        );
        assert_eq!(
            resolve_value("bm #2; PV: e2e4;", false).unwrap(),
            "bm #2; PV: e2e4;"
        );
    }

    #[test]
    fn resolve_at_reads_file() {
        let dir = std::env::temp_dir();
        let path = dir.join("c4_e5_mate_test_resolve.txt");
        std::fs::write(&path, "  8/8/8/8/8/8/8/4k3 w - - 0 1  \n").unwrap();
        let trimmed = resolve_value(&format!("@{}", path.display()), true).unwrap();
        assert_eq!(trimmed, "8/8/8/8/8/8/8/4k3 w - - 0 1");
        let untrimmed = resolve_value(&format!("@{}", path.display()), false).unwrap();
        assert_eq!(untrimmed, "  8/8/8/8/8/8/8/4k3 w - - 0 1  \n");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn resolve_at_missing_errors() {
        let err = resolve_value("@/nonexistent/c4_e5_mate_test_missing.txt", true).unwrap_err();
        assert!(err.starts_with("cannot read "));
    }

    #[test]
    fn normalise_reached_for_two_field_fen() {
        let two_field = "6r1/p3p1rk/1p1pPp1p/q3n2R/4P3/3BR2P/PPP2QP1/7K w";
        let result = normalise(two_field).expect("two-field FEN should normalise");
        assert_eq!(
            result,
            "6r1/p3p1rk/1p1pPp1p/q3n2R/4P3/3BR2P/PPP2QP1/7K w - - 0 1"
        );
    }
}
