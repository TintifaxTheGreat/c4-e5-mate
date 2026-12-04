//! Argument parsing and the option types shared by the `--fen` and `--epd`
//! modes.

use crate::cmd::run_epd::run_epd_mode;
use crate::cmd::run_fen::run_fen_mode;
use c4_e5_mate::mate_finder::constants::{DEFAULT_MAX_PLY, MAX_TABLE_PLY};
use c4_e5_mate::mate_finder::fen::normalise;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Best,
    Lines,
    Pgn,
    Dot,
}

pub(crate) enum Destination {
    File(PathBuf),
    Stdout,
}

pub(crate) struct FenOptions {
    pub(crate) fen: String,
    pub(crate) max_ply: usize,
    pub(crate) format: Format,
    pub(crate) out: Option<PathBuf>,
    pub(crate) no_progress: bool,
    pub(crate) stats: bool,
    pub(crate) memo_mb: Option<usize>,
    pub(crate) forced: bool,
    pub(crate) weighted_defender: bool,
    pub(crate) profile_root: bool,
    pub(crate) max_time: Option<f64>,
    /// Number of threads for root-move evaluation. 1 = deterministic baseline.
    pub(crate) threads: usize,
}

pub(crate) struct EpdOptions {
    pub(crate) content: String,
    pub(crate) max_mate: i32,
    pub(crate) limit: Option<usize>,
    pub(crate) verbose: bool,
    pub(crate) max_time: Option<f64>,
    pub(crate) memo_mb: Option<usize>,
    /// Number of positions to search concurrently. Each position is searched
    /// single-threaded; `--threads N` here means N independent positions in
    /// flight, not N threads per position.
    pub(crate) threads: usize,
}

fn usage() -> ! {
    eprintln!(
        "usage: c4-e5-mate --fen FEN|@FILE [--max-ply N] [--format best|lines|pgn|dot] [--out FILE] [--no-progress] [--stats] [--memo-mb N] [--forced] [--profile-root] [--max-time SECONDS] [--threads N] [--weighted-defender]"
    );
    eprintln!(
        "       c4-e5-mate --epd EPD|@FILE [--max-mate N] [--limit N] [--verbose] [--max-time SECONDS] [--memo-mb N] [--threads N]"
    );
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

pub(crate) fn parse_args() -> Result<Box<dyn FnOnce()>, String> {
    let mut fen: Option<String> = None;
    let mut max_ply: Option<usize> = None;
    let mut format: Option<Format> = None;
    let mut out: Option<PathBuf> = None;
    let mut no_progress = false;
    let mut stats = false;
    let mut memo_mb: Option<usize> = None;
    let mut forced = false;
    let mut weighted_defender = false;
    let mut profile_root = false;
    let mut max_time: Option<f64> = None;
    let mut threads: usize = 1;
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
                let n: usize = value
                    .parse()
                    .map_err(|_| format!("invalid --max-ply: {}", value))?;
                if n > MAX_TABLE_PLY {
                    return Err(format!(
                        "--max-ply {} exceeds the maximum of {}; ply values are \
                         stored in 7-bit fields in the transposition table",
                        n, MAX_TABLE_PLY
                    ));
                }
                max_ply = Some(n);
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
            "--memo-mb" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --memo-mb".to_string())?;
                memo_mb = Some(
                    value
                        .parse()
                        .map_err(|_| format!("invalid --memo-mb: {}", value))?,
                );
            }
            "--forced" => {
                if epd_file.is_some() {
                    return Err("--forced belongs to --fen mode, not --epd mode".to_string());
                }
                forced = true;
            }
            "--weighted-defender" => {
                if epd_file.is_some() {
                    return Err(
                        "--weighted-defender belongs to --fen mode, not --epd mode".to_string(),
                    );
                }
                weighted_defender = true;
            }
            "--profile-root" => {
                if epd_file.is_some() {
                    return Err(
                        "--profile-root belongs to --fen mode, not --epd mode".to_string(),
                    );
                }
                profile_root = true;
            }
            "--max-time" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --max-time".to_string())?;
                let secs = value
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --max-time: {}", value))?;
                if secs <= 0.0 {
                    return Err(format!("--max-time must be positive, got {}", value));
                }
                max_time = Some(secs);
            }
            "--threads" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --threads".to_string())?;
                let n: usize = value
                    .parse()
                    .map_err(|_| format!("invalid --threads: {}", value))?;
                if n == 0 {
                    return Err(format!("--threads must be at least 1, got {}", value));
                }
                let max = std::thread::available_parallelism()
                    .map(|p| p.get())
                    .unwrap_or(64);
                if n > max {
                    return Err(format!(
                        "--threads {} exceeds the detected core count {}",
                        n, max
                    ));
                }
                threads = n;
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
                memo_mb,
                forced,
                weighted_defender,
                profile_root,
                max_time,
                threads,
            };
            run_fen_mode(&opts);
        })),
        (None, Some(content)) => Ok(Box::new(move || {
            let opts = EpdOptions {
                content,
                max_mate: max_mate.unwrap_or(4),
                limit,
                verbose,
                max_time,
                memo_mb,
                threads,
            };
            run_epd_mode(&opts);
        })),
        (None, None) => Err("either --fen or --epd is required".to_string()),
        (Some(_), Some(_)) => unreachable!(),
    }
}

pub(crate) fn usage_and_exit() -> ! {
    usage()
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_e5_mate::mate_finder::fen::normalise;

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
