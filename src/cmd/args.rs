//! Argument parsing and the option types shared by the `--fen` and `--epd`
//! modes.

use crate::cmd::run_epd::run_epd_mode;
use crate::cmd::run_fen::run_fen_mode;
use c4_e5_mate::mate_finder::constants::DEFAULT_MAX_PLY;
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
    pub(crate) min_cache_horizon: usize,
    pub(crate) memo_mb: Option<usize>,
    pub(crate) forced: bool,
    pub(crate) profile_root: bool,
}

pub(crate) struct EpdOptions {
    pub(crate) content: String,
    pub(crate) max_mate: i32,
    pub(crate) limit: Option<usize>,
    pub(crate) verbose: bool,
}

fn usage() -> ! {
    eprintln!(
        "usage: c4-e5-mate --fen FEN|@FILE [--max-ply N] [--format best|lines|pgn|dot] [--out FILE] [--no-progress] [--stats] [--min-cache-horizon N] [--memo-mb N] [--forced] [--profile-root]"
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

pub(crate) fn parse_args() -> Result<Box<dyn FnOnce()>, String> {
    let mut fen: Option<String> = None;
    let mut max_ply: Option<usize> = None;
    let mut format: Option<Format> = None;
    let mut out: Option<PathBuf> = None;
    let mut no_progress = false;
    let mut stats = false;
    let mut min_cache_horizon: Option<usize> = None;
    let mut memo_mb: Option<usize> = None;
    let mut forced = false;
    let mut profile_root = false;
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
            "--memo-mb" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --memo-mb".to_string())?;
                if epd_file.is_some() {
                    return Err("--memo-mb belongs to --fen mode, not --epd mode".to_string());
                }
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
            "--profile-root" => {
                if epd_file.is_some() {
                    return Err(
                        "--profile-root belongs to --fen mode, not --epd mode".to_string(),
                    );
                }
                profile_root = true;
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
                memo_mb,
                forced,
                profile_root,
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
