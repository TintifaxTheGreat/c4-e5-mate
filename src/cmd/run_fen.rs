//! The `--fen` mode: solve one position and write the solution in the chosen
//! format.

use crate::cmd::args::{Destination, FenOptions, Format};
use crate::cmd::progress::Progress;
use c4_e5_mate::mate_finder::output::{write_dot_graph, write_pgn};
use c4_e5_mate::mate_finder::position::{Position, ProgressEvent};
use cozy_chess::util;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::time;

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

fn build_position(opts: &FenOptions) -> Position {
    let position = Position::new(opts.fen.clone(), opts.max_ply);
    let position = match opts.memo_mb {
        Some(mb) => position.with_memo_mb(mb),
        None => position,
    };
    let position = if opts.forced {
        position.with_forced()
    } else {
        position
    };
    let position = if opts.weighted_defender {
        position.with_weighted_defender_sort()
    } else {
        position
    };
    let position = if opts.profile_root {
        position.with_profile_root()
    } else {
        position
    };
    let position = match opts.max_time {
        Some(secs) => position.with_time_budget(std::time::Duration::from_secs_f64(secs)),
        None => position,
    };
    position.with_threads(opts.threads)
}

fn print_stats(position: &Position) {
    let stats = position.stats();
    eprintln!(
        "stats: nodes={} probes={} exact_hits={} failed_hits={} misses={} inserts={} peak_entries={} table_mb={} peak_rss_mb={}",
        stats.nodes,
        stats.probes,
        stats.exact_hits,
        stats.failed_hits,
        stats.misses,
        stats.inserts,
        stats.peak_entries,
        stats.table_mb,
        stats.peak_rss_mb,
    );
    let mut rows: Vec<(usize, u64)> = Vec::new();
    for (i, &count) in stats.horizon_inserts.iter().enumerate() {
        if count != 0 {
            rows.push((i, count));
        }
    }
    rows.reverse();
    let total: u64 = rows.iter().map(|(_, c)| *c).sum();
    let mut above: u64 = 0;
    for (horizon, count) in rows.iter().rev() {
        eprintln!(
            "horizon {:>4}  inserts {:>10}  cumulative>= {:>10}",
            horizon,
            count,
            total - above
        );
        above += count;
    }
}

/// Prints the per-root-move cost distribution for the deepest depth searched.
///
/// The share column is what matters: if one move dominates, splitting the root
/// across threads cannot help, because the other threads run out of work while
/// that subtree is still being proven.
fn print_root_profile(position: &Position) {
    let mut profile = position.root_profile();
    if profile.is_empty() {
        eprintln!("root profile: no data");
        return;
    }
    let total: f64 = profile.iter().map(|(_, d)| d.as_secs_f64()).sum();
    profile.sort_by_key(|a| std::cmp::Reverse(a.1));
    eprintln!(
        "root profile: {} moves, {:.3} s total",
        profile.len(),
        total
    );
    for (i, (mv, d)) in profile.iter().enumerate() {
        let share = if total > 0.0 {
            100.0 * d.as_secs_f64() / total
        } else {
            0.0
        };
        eprintln!(
            "  {:>2}. {:<8} {:>9.3} s  {:>5.1}%",
            i + 1,
            mv.to_string(),
            d.as_secs_f64(),
            share
        );
    }
}

/// Reports the forced-mate distance once, then every root move that achieves
/// it, one per line in standard algebraic notation.
///
/// The distance is a property of the position rather than of any one move:
/// every move listed mates in the same minimum number of moves, so repeating
/// it per move would be noise.
fn run_best_mode(opts: &FenOptions) {
    let destination = destination_of(&opts.out);
    let time_start = time::Instant::now();
    let position = build_position(opts);
    let mut progress = progress_for(opts);
    progress.set_node_counter(position.node_counter());
    progress.set_progress_counters(position.progress_counters());

    let found = position.best_moves_with_progress(|event| match event {
        ProgressEvent::DepthStarted { depth, .. } => progress.depth_started(depth),
        ProgressEvent::DepthFinished { depth, elapsed } => progress.depth_finished(depth, elapsed),
    });

    progress.finish();

    if opts.stats {
        print_stats(&position);
    }
    if opts.profile_root {
        print_root_profile(&position);
    }

    let (mut out, _label) = open_destination(&destination);
    match found {
        Some((plies, moves)) => {
            writeln!(out, "mate in {}", plies.div_ceil(2)).expect("Cannot write output.");
            for mv in &moves {
                writeln!(out, "{}", util::display_san_move(&position.board, *mv))
                    .expect("Cannot write output.");
            }
            if position.was_truncated() {
                eprintln!(
                    "note: search was truncated; mate proven at depth {} within the time budget",
                    plies
                );
            }
        }
        None if position.was_truncated() => {
            // No ply count: the deepest completed depth is not tracked by the
            // driver, so any number here would be invented. Reporting it would
            // need the driver to expose the last completed depth.
            writeln!(
                out,
                "search truncated after {:.1} s; no forced mate proven",
                time_start.elapsed().as_secs_f64()
            )
            .expect("Cannot write output.");
        }
        None => {
            writeln!(out, "no forced mate within {} plies", position.max_ply)
                .expect("Cannot write output.");
        }
    }
    out.flush().expect("Cannot flush output.");
}

pub(crate) fn run_fen_mode(opts: &FenOptions) {
    if opts.format == Format::Best {
        run_best_mode(opts);
        return;
    }

    let destination = destination_of(&opts.out);
    let to_stdout = matches!(destination, Destination::Stdout);
    let time_start = time::Instant::now();
    let position = build_position(opts);

    let mut progress = progress_for(opts);
    progress.set_node_counter(position.node_counter());
    progress.set_progress_counters(position.progress_counters());

    position.mate_distance_with_progress(|event| match event {
        ProgressEvent::DepthStarted { depth, .. } => progress.depth_started(depth),
        ProgressEvent::DepthFinished { depth, elapsed } => progress.depth_finished(depth, elapsed),
    });

    progress.finish();

    if opts.stats {
        print_stats(&position);
    }
    if opts.profile_root {
        print_root_profile(&position);
    }

    let truncated = position.was_truncated();
    let elapsed = time_start.elapsed();

    if truncated {
        // No ply count: the deepest completed depth is not tracked by the
        // driver, so any number here would be invented. Reporting it would
        // need the driver to expose the last completed depth.
        eprintln!(
            "search truncated after {:.1} s; no forced mate proven",
            elapsed.as_secs_f64()
        );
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
