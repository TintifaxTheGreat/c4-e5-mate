//! Binary entry point: sets up file logging, then writes the forced-mate
//! solution in the selected format.
//!
//! Usage:
//!
//! `c4-e5-mate [--fen FEN] [--max-ply N] [--format lines|pgn|dot] [--out FILE]`
//!
//! Defaults reproduce the original behaviour: the built-in position, the flat
//! line format, and `solutions.txt`. `--out -` writes to stdout instead. The
//! lines format streams through `for_each_solution`, so memory stays flat and a
//! per-million-line progress message is printed while it runs; `pgn` and `dot`
//! use the writers in `output`. Progress and the final count go to stdout for a
//! file destination and to stderr when the solution itself goes to stdout, so
//! the two streams never interleave.

#[allow(dead_code)]
mod cmd;

use c4_e5_mate::mate_finder::output::{write_dot, write_pgn};
use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::time;

const DEFAULT_FEN: &str = "4k3/8/8/8/8/8/4K3/2BB4 w - - 0 1";
const DEFAULT_MAX_PLY: usize = 27;
const DEFAULT_OUTPUT: &str = "solutions.txt";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Lines,
    Pgn,
    Dot,
}

struct Options {
    fen: String,
    max_ply: usize,
    format: Format,
    out: Option<PathBuf>,
}

enum Destination {
    File(PathBuf),
    Stdout,
}

fn usage() -> ! {
    eprintln!("usage: c4-e5-mate [--fen FEN] [--max-ply N] [--format lines|pgn|dot] [--out FILE]");
    std::process::exit(2);
}

/// Parses the command line by hand, in the same style as `epd_suite`.
///
/// An unknown option or a malformed value exits with status 2. A missing value
/// prints the usage line. `--out -` is accepted here and interpreted as stdout
/// when the destination is resolved.
fn parse_args() -> Options {
    let mut opts = Options {
        fen: DEFAULT_FEN.to_string(),
        max_ply: DEFAULT_MAX_PLY,
        format: Format::Lines,
        out: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fen" => opts.fen = args.next().unwrap_or_else(|| usage()),
            "--max-ply" => {
                let value = args.next().unwrap_or_else(|| usage());
                opts.max_ply = value.parse().unwrap_or_else(|_| {
                    eprintln!("invalid --max-ply: {}", value);
                    std::process::exit(2);
                });
            }
            "--format" => {
                let value = args.next().unwrap_or_else(|| usage());
                opts.format = match value.as_str() {
                    "lines" => Format::Lines,
                    "pgn" => Format::Pgn,
                    "dot" => Format::Dot,
                    _ => {
                        eprintln!("invalid --format: {}", value);
                        std::process::exit(2);
                    }
                };
            }
            "--out" => opts.out = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            unknown => {
                eprintln!("unknown option: {}", unknown);
                usage();
            }
        }
    }
    opts
}

/// Resolves the destination, treating an absent `--out` as `solutions.txt` so a
/// bare run keeps the original behaviour, and `--out -` as stdout.
fn destination(opts: &Options) -> Destination {
    match &opts.out {
        Some(path) if path.to_str() == Some("-") => Destination::Stdout,
        Some(path) => Destination::File(path.clone()),
        None => Destination::File(PathBuf::from(DEFAULT_OUTPUT)),
    }
}

/// Prints the running line count to the stream that is not carrying the
/// solution: stderr when the solution is on stdout, otherwise stdout.
fn report_progress(to_stdout: bool, count: u64, start: time::Instant) {
    if to_stdout {
        eprintln!("{} lines written after {:?}", count, start.elapsed());
    } else {
        println!("{} lines written after {:?}", count, start.elapsed());
    }
}

/// Prints the final elapsed time, plus the line count when the lines format
/// tracked one, to the same stream chosen for progress messages.
fn report_summary(to_stdout: bool, elapsed: time::Duration, count: Option<u64>, label: &str) {
    let summary = match count {
        Some(count) => format!(
            "Elapsed time: {:?}\nMate lines written to {}: {}",
            elapsed, label, count
        ),
        None => format!("Elapsed time: {:?}", elapsed),
    };
    if to_stdout {
        eprintln!("{}", summary);
    } else {
        println!("{}", summary);
    }
}

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let opts = parse_args();
            let destination = destination(&opts);
            let to_stdout = matches!(destination, Destination::Stdout);
            let time_start = time::Instant::now();
            let position = Position::new(opts.fen, opts.max_ply);

            let (mut out, label): (Box<dyn Write>, String) = match &destination {
                Destination::File(path) => (
                    Box::new(BufWriter::new(File::create(path).unwrap_or_else(|error| {
                        eprintln!("cannot create {}: {}", path.display(), error);
                        std::process::exit(1);
                    }))),
                    path.display().to_string(),
                ),
                Destination::Stdout => (Box::new(BufWriter::new(io::stdout())), "-".to_string()),
            };

            let mut count: Option<u64> = None;
            let result = match opts.format {
                Format::Lines => {
                    let mut written = 0u64;
                    position.for_each_solution(|moves| {
                        let line = moves
                            .iter()
                            .map(|m| m.to_string())
                            .collect::<Vec<String>>()
                            .join(", ");
                        writeln!(out, "{}", line).expect("Cannot write output.");
                        written += 1;
                        if written.is_multiple_of(1_000_000) {
                            report_progress(to_stdout, written, time_start);
                        }
                    });
                    count = Some(written);
                    Ok(())
                }
                Format::Pgn => write_pgn(&position, &mut out),
                Format::Dot => write_dot(&position, &mut out),
            };
            if let Err(error) = result {
                eprintln!("cannot write output: {}", error);
                std::process::exit(1);
            }

            out.flush().expect("Cannot flush output.");
            let elapsed = time_start.elapsed();
            report_summary(to_stdout, elapsed, count, &label);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
