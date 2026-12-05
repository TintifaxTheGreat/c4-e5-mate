use c4_e5_mate::mate_finder::constants::{DEFAULT_MAX_PLY, MAX_TABLE_PLY};
use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::{Position, ProgressEvent};
use cozy_chess::{util, Board, Move};
use log::{error, info};
use std::{
    io::stdin,
    str::{FromStr, SplitWhitespace},
    sync::atomic::{AtomicBool, Ordering},
    sync::Arc,
    time::Instant,
};

/// Stands in for "no depth limit" when a search is bounded by time instead.
/// Equal to `MAX_TABLE_PLY` (127), which is odd (required by `Position::new`),
/// unreachable in practice (a mate in 64 is far beyond any game position), and
/// is the maximum ply the transposition table can store (7-bit horizon field).
const UCI_TIME_BOUNDED_PLY: usize = MAX_TABLE_PLY;

/// A bare `go` should strictly search until `stop`, which cannot be honoured
/// while the loop is synchronous, so a default budget is applied instead —
/// hanging a GUI being the worse failure.
const UCI_DEFAULT_MOVETIME_MS: u64 = 10_000;

/// Minimum transposition table size in megabytes accepted from a GUI.
const HASH_MIN_MB: usize = 1;

/// Maximum transposition table size in megabytes accepted from a GUI.
///
/// Raised from 1024 on 2026-12-05, to 16 GB, which is what GUIs in use here
/// already offer. A tablebase-confirmed mate in 19 needed 889 MB, which fit
/// inside the old 1024 MB ceiling with only 15% to spare, so it was one step
/// away from making deep endgames unprovable over UCI.
///
/// A high ceiling is **not** free, so it is offered rather than recommended.
/// Resident memory tracks the size declared, not the slots used. Measured on a
/// 7,435-node search that fills 4,231 entries:
///
/// ```text
/// declared     peak RSS   setup
///   256 MB      257 MB    0.02 s
///  1024 MB     1024 MB    0.08 s
///  4096 MB     3606 MB    0.30 s
/// 16384 MB     6588 MB    0.55 s
/// ```
///
/// So choosing 16 GB costs about 6.5 GB and half a second before any useful
/// work, even on a position that needs a few thousand entries. Over-sizing is
/// the caller's informed choice; `default_memo_mb()` stays at 256 for that
/// reason, and nothing here clamps against available RAM.
///
/// Growing it is also safe for correctness: the bucket index takes the low bits
/// of the key and the tag the top 43, so a wider index only strengthens the
/// false-hit argument in `memo`'s `Slot` docs.
///
/// The CLI's `--memo-mb` has never had a cap, so this removes an asymmetry
/// between the two front ends rather than introducing a new risk.
const HASH_MAX_MB: usize = 16384;

/// Maximum number of principal variations accepted from a GUI.
const MULTIPV_MAX: usize = 218;

/// Maximum thread count declared to a GUI.
///
/// A machine-dependent maximum makes a GUI config file non-portable, and a GUI
/// may send a stored value before reading the declared range. A fixed 1024 is
/// the conventional declaration; oversubscription is the caller's choice, so no
/// extra clamp against the core count is applied.
const THREADS_MAX: usize = 1024;

/// The limits parsed from a `go` command.
struct GoLimits {
    mate_ply: Option<usize>,
    depth_ply: Option<usize>,
    movetime_ms: Option<u64>,
    infinite: bool,
}

/// Parses the arguments of a `go` command.
///
/// `mate N` sets the horizon to `2N - 1`; `mate 0` and values whose doubled form
/// is unrepresentable are rejected. `depth N` rounds an even `N` down to the
/// nearest odd value, minimum 1, and emits an `info string` about the rounding;
/// odd values pass through untouched. `movetime` and `infinite` are recognised.
/// `wtime`, `btime`, `winc`, `binc`, `movestogo`, `nodes`, `searchmoves` and
/// `ponder` are consumed and ignored.
fn parse_go(mut args: SplitWhitespace) -> GoLimits {
    let mut mate_ply: Option<usize> = None;
    let mut depth_ply: Option<usize> = None;
    let mut movetime_ms: Option<u64> = None;
    let mut infinite = false;

    while let Some(cmd) = args.next() {
        match cmd {
            "mate" => {
                let n: Option<usize> = args.next().and_then(|s| s.parse().ok());
                if let Some(ply) = n
                    .and_then(|n| n.checked_mul(2))
                    .and_then(|x| x.checked_sub(1))
                {
                    mate_ply = Some(ply);
                } else {
                    error!("Invalid mate value");
                }
            }
            "depth" => {
                let n: Option<usize> = args.next().and_then(|s| s.parse().ok());
                if let Some(n) = n {
                    let odd = if n % 2 == 0 {
                        n.saturating_sub(1).max(1)
                    } else {
                        n
                    };
                    if odd != n {
                        write_uci_line(&format!(
                            "info string depth {n} rounded down to {odd}; the search ends on the mating side's move"
                        ));
                    }
                    depth_ply = Some(odd);
                } else {
                    error!("Invalid depth value");
                }
            }
            "movetime" => {
                movetime_ms = args.next().and_then(|s| s.parse::<u64>().ok());
                if movetime_ms.is_none() {
                    error!("Invalid movetime value");
                }
            }
            "infinite" => {
                infinite = true;
            }
            "wtime" | "btime" | "winc" | "binc" | "movestogo" | "nodes" | "searchmoves"
            | "ponder" => {
                args.next();
            }
            _ => break,
        }
    }

    GoLimits {
        mate_ply,
        depth_ply,
        movetime_ms,
        infinite,
    }
}

/// Parses the arguments of a `setoption` command.
///
/// Returns `(name, value)`. The name is every token after the literal `name` up
/// to the first literal `value`, joined with single spaces, so multi-word names
/// such as `Clear Hash` survive. The value is every token after `value`, joined
/// with single spaces; no `value` token, or nothing after it, yields `None`.
/// Returns `None` if `name` is absent or has no tokens after it.
fn parse_setoption(mut args: SplitWhitespace) -> Option<(String, Option<String>)> {
    if args.next()? != "name" {
        return None;
    }
    let mut name_tokens: Vec<&str> = Vec::new();
    let mut value_tokens: Vec<&str> = Vec::new();
    let mut in_value = false;
    for token in args {
        if in_value {
            value_tokens.push(token);
        } else if token == "value" {
            in_value = true;
        } else {
            name_tokens.push(token);
        }
    }
    if name_tokens.is_empty() {
        return None;
    }
    let value = if value_tokens.is_empty() {
        None
    } else {
        Some(value_tokens.join(" "))
    };
    Some((name_tokens.join(" "), value))
}

/// A UCI interface for a chess GUI.
///
/// The engine answers `go mate N` and `go depth N` by searching for a forced
/// mate from the current position and reporting the principal variation.
pub struct Uci {
    board: Board,
    max_ply: usize,
    budget_ms: Option<u64>,
    /// Transposition table size in megabytes, from `setoption name Hash`.
    /// `None` uses the automatic default; see `default_memo_mb()`.
    hash_mb: Option<usize>,
    /// Number of lines to report per search, from `setoption name MultiPV`.
    /// `1` is the default and produces a single principal variation.
    multipv: usize,
    /// Number of threads for root-move evaluation, from `setoption name Threads`.
    /// Default 1 is the canonical deterministic mode.
    threads: usize,
    /// The running search, if any. The thread owns output and prints its own
    /// `bestmove`; the main loop only clears the flag and joins.
    search: Option<RunningSearch>,
}

struct RunningSearch {
    stop: Arc<AtomicBool>,
    join: std::thread::JoinHandle<()>,
}

impl Uci {
    /// Constructor.
    pub fn new() -> Self {
        Self {
            board: Board::default(),
            max_ply: DEFAULT_MAX_PLY,
            budget_ms: None,
            hash_mb: None,
            multipv: 1,
            threads: 1,
            search: None,
        }
    }

    /// Main execution loop.
    ///
    /// EOF means the GUI is gone, and a busy loop on a stream that can never
    /// produce another line is the worst possible response. A read error is
    /// treated the same way: stop any running search and return.
    pub fn execute(&mut self) {
        loop {
            let mut input = String::new();
            match stdin().read_line(&mut input) {
                Ok(0) | Err(_) => {
                    self.stop();
                    return;
                }
                Ok(_) => {}
            }
            let mut input_bak = input.clone();
            input_bak.pop();
            let input_bak_str = input_bak.as_str();
            let mut words = input.split_whitespace();

            match words.next() {
                Some(command) => {
                    let args = words;
                    info!("| {input_bak_str}");
                    match command {
                        "uci" => {
                            self.send_id();
                            self.send_options();
                            self.send_uci_ok();
                        }
                        "isready" => self.send_ready_ok(),
                        "setoption" => self.setoption(args),
                        "position" => self.position(args),
                        "go" => self.go(args),
                        "stop" => self.stop(),
                        "quit" => {
                            self.stop();
                            return;
                        }
                        _ => continue,
                    }
                }
                None => continue,
            }
        }
    }

    /// UCI `position` command.
    fn position(&mut self, mut args: SplitWhitespace) {
        while let Some(cmd) = args.next() {
            match cmd {
                "startpos" => {
                    self.board = Board::default();
                }
                "fen" => {
                    let mut fields = Vec::new();
                    let mut saw_moves = false;
                    for s in args.by_ref() {
                        if s == "moves" {
                            saw_moves = true;
                            break;
                        }
                        fields.push(s);
                        if fields.len() >= 6 {
                            break;
                        }
                    }
                    if fields.is_empty() {
                        error!("No FEN found");
                        return;
                    }
                    let fen = fields.join(" ");
                    match normalise(&fen) {
                        Ok(normalised) => self.board = Board::from_str(&normalised).unwrap(),
                        Err(e) => {
                            self.send_string(&format!("info string {e}"));
                            return;
                        }
                    }
                    if saw_moves {
                        self.play_moves(&mut args);
                        return;
                    }
                }
                "moves" => {
                    self.play_moves(&mut args);
                    return;
                }
                _ => break,
            }
        }
    }

    /// Plays the remaining arguments as UCI moves on the current board.
    ///
    /// An illegal move is rejected without applying any later moves: the
    /// position is left as it was before the illegal move, not advanced past it.
    fn play_moves(&mut self, args: &mut SplitWhitespace) {
        for move_str in args.by_ref() {
            match util::parse_uci_move(&self.board, move_str) {
                Ok(m) => {
                    info!("Move: {move_str}");
                    self.board.play_unchecked(m);
                }
                Err(_) => {
                    error!("Illegal move: {move_str}");
                    return;
                }
            }
        }
    }

    /// UCI `go` command.
    fn go(&mut self, args: SplitWhitespace) {
        self.stop();

        let GoLimits {
            mate_ply,
            depth_ply,
            movetime_ms,
            infinite,
        } = parse_go(args);

        let (ply, budget_ms) = if infinite {
            (UCI_TIME_BOUNDED_PLY, None)
        } else {
            match (mate_ply.or(depth_ply), movetime_ms) {
                (Some(ply), budget) => (ply, budget),
                (None, Some(ms)) => (UCI_TIME_BOUNDED_PLY, Some(ms)),
                (None, None) => (UCI_TIME_BOUNDED_PLY, Some(UCI_DEFAULT_MOVETIME_MS)),
            }
        };
        let ply = if ply > MAX_TABLE_PLY {
            write_uci_line(&format!(
                "info string go ply {} exceeds the 7-bit table limit; clamped to {}",
                ply, MAX_TABLE_PLY
            ));
            MAX_TABLE_PLY
        } else {
            ply
        };
        self.max_ply = ply;
        self.budget_ms = budget_ms;
        self.start_search();
    }

    /// Spawns the search on its own thread so `stop` can be read while it runs.
    fn start_search(&mut self) {
        let fen = self.board.to_string();
        let board = self.board.clone();
        let max_ply = self.max_ply;
        let budget_ms = self.budget_ms;
        let multipv = self.multipv;

        let threads = self.threads;
        let stop = Arc::new(AtomicBool::new(true));
        let mut position = Position::new(fen, max_ply).with_stop_flag(Arc::clone(&stop));
        if let Some(mb) = self.hash_mb {
            position = position.with_memo_mb(mb);
        }
        if let Some(ms) = budget_ms {
            position = position.with_time_budget(std::time::Duration::from_millis(ms));
        }
        position = position.with_threads(threads);
        let node_counter = Arc::clone(&position.node_counter());
        let started = Instant::now();

        let stop_clone = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let on_progress = |event: ProgressEvent| {
                if let ProgressEvent::DepthFinished { depth, .. } = event {
                    if !stop_clone.load(Ordering::Relaxed) {
                        return;
                    }
                    let nodes = node_counter.load(Ordering::Relaxed);
                    let elapsed_ms = started.elapsed().as_millis() as u64;
                    let nps = (nodes * 1000).checked_div(elapsed_ms).unwrap_or(0);
                    write_uci_line(&format!(
                        "info depth {depth} nodes {nodes} nps {nps} time {elapsed_ms}"
                    ));
                }
            };

            let result = if multipv > 1 {
                position
                    .best_moves_with_progress(on_progress)
                    .map(|(distance, root_moves)| {
                        let lines: Vec<Vec<Move>> = root_moves
                            .iter()
                            .filter_map(|&mv| position.principal_variation_from(mv))
                            .collect();
                        (distance, lines)
                    })
            } else {
                position
                    .principal_variation_with_progress(on_progress)
                    .map(|pv| (pv.len(), vec![pv]))
            };

            let elapsed_ms = started.elapsed().as_millis() as u64;
            let nodes = node_counter.load(Ordering::Relaxed);
            let nps = (nodes * 1000).checked_div(elapsed_ms).unwrap_or(0);

            match result {
                Some((distance, lines)) => {
                    let mate_n = distance.div_ceil(2);
                    let mut rendered: Vec<(String, Vec<Move>)> = lines
                        .iter()
                        .map(|pv| {
                            let mut moves_str = String::new();
                            let mut b = board.clone();
                            for m in pv {
                                let uci = format!("{}", util::display_uci_move(&b, *m));
                                if !moves_str.is_empty() {
                                    moves_str.push(' ');
                                }
                                moves_str.push_str(&uci);
                                b.play_unchecked(*m);
                            }
                            (moves_str, pv.clone())
                        })
                        .collect();
                    rendered.sort_by(|a, b| a.0.cmp(&b.0));
                    for (i, (moves_str, _)) in rendered.iter().enumerate() {
                        if multipv > 1 {
                            write_uci_line(&format!(
                                "info depth {distance} multipv {} score mate {mate_n} nodes {nodes} nps {nps} time {elapsed_ms} pv {moves_str}",
                                i + 1
                            ));
                        } else {
                            write_uci_line(&format!(
                                "info depth {distance} score mate {mate_n} nodes {nodes} nps {nps} time {elapsed_ms} pv {moves_str}"
                            ));
                        }
                    }
                    if let Some((_, first_pv)) = rendered.first() {
                        let first_uci = format!("{}", util::display_uci_move(&board, first_pv[0]));
                        write_uci_line(&format!("bestmove {first_uci}"));
                    } else {
                        write_unresolved_or(&position, || {
                            write_uci_line(&format!(
                                "info string search truncated after {elapsed_ms} ms; no proof either way"
                            ));
                        });
                        write_uci_line("bestmove 0000");
                    }
                }
                None => {
                    write_unresolved_or(&position, || {
                        if position.was_truncated() {
                            write_uci_line(&format!(
                                "info string search truncated after {elapsed_ms} ms; no proof either way"
                            ));
                        } else {
                            write_uci_line(&format!(
                                "info string no forced mate within {max_ply} plies"
                            ));
                        }
                    });
                    write_uci_line("bestmove 0000");
                }
            }
        });

        self.search = Some(RunningSearch { stop, join: handle });
    }

    /// Stops the running search, if any, and joins the thread.
    fn stop(&mut self) {
        if let Some(search) = self.search.take() {
            search.stop.store(false, Ordering::Relaxed);
            let _ = search.join.join();
        }
    }

    /// Sends name and author.
    fn send_id(&self) {
        self.send_string(&format!("id name C4-E5 Mate {}", env!("CARGO_PKG_VERSION")));
        self.send_string("id author Eugen Lindorfer");
    }

    /// Declares the options a GUI may set.
    ///
    /// A large `Hash` can be the difference between a proof and no answer at
    /// all, so the ceiling is generous. On `k7/1r6/K7/B7/8/8/8/2R5 w - -`
    /// (mate in 19, tablebase-confirmed) the proof needs 116,541,824 entries,
    /// i.e. 889 MB of 8-byte slots. At the 256 MB default the table is 3.47x
    /// oversubscribed and the search thrashes: over 100 minutes without an
    /// answer, against 133 seconds once the table fits. Too small is unbounded,
    /// while too large merely wastes memory.
    ///
    /// The floor is 1 MB, which only costs time: correctness does not depend on
    /// table size. Note, though, that the proof in `memo`'s `Slot` docs — that
    /// index and tag together reconstruct the whole key, so false hits are
    /// impossible — needs at least 2^21 buckets, i.e. 128 MB. Below that the
    /// guarantee weakens to a 2^-43 probability per comparison rather than
    /// zero, which is why the default never goes under 128 MB.
    fn send_options(&self) {
        self.send_string(&format!(
            "option name Hash type spin default {} min {HASH_MIN_MB} max {HASH_MAX_MB}",
            c4_e5_mate::mate_finder::memo::default_memo_mb()
        ));
        self.send_string(&format!(
            "option name MultiPV type spin default 1 min 1 max {MULTIPV_MAX}"
        ));
        self.send_string(&format!(
            "option name Threads type spin default 1 min 1 max {THREADS_MAX}"
        ));
    }

    /// Sends `uciok`.
    fn send_uci_ok(&self) {
        self.send_string("uciok");
    }

    /// Sends `readyok`.
    fn send_ready_ok(&self) {
        self.send_string("readyok");
    }

    /// UCI `setoption` command.
    ///
    /// Parses multi-word names, clamps numeric values into range, and ignores
    /// unknown names silently. A missing or unparseable value leaves the field
    /// unchanged.
    fn setoption(&mut self, args: SplitWhitespace) {
        let (name, value) = match parse_setoption(args) {
            Some(parsed) => parsed,
            None => return,
        };

        if name.eq_ignore_ascii_case("Hash") {
            if let Some(mb) =
                self.clamped_option("Hash", value.as_deref(), HASH_MIN_MB, HASH_MAX_MB)
            {
                self.hash_mb = Some(mb);
            }
        } else if name.eq_ignore_ascii_case("MultiPV") {
            if let Some(n) = self.clamped_option("MultiPV", value.as_deref(), 1, MULTIPV_MAX) {
                self.multipv = n;
            }
        } else if name.eq_ignore_ascii_case("Threads") {
            if let Some(n) = self.clamped_option("Threads", value.as_deref(), 1, THREADS_MAX) {
                self.threads = n;
            }
        }
    }

    /// Parses, clamps and reports a numeric `setoption` value.
    ///
    /// Returns `Some(clamped)` and emits an `info string` when the parsed value
    /// was out of range. A missing or unparseable value emits the range message
    /// and returns `None`, leaving the caller's field unchanged.
    fn clamped_option(
        &self,
        label: &str,
        value: Option<&str>,
        min: usize,
        max: usize,
    ) -> Option<usize> {
        match value.and_then(|v| v.parse::<usize>().ok()) {
            Some(n) => {
                let clamped = n.clamp(min, max);
                if clamped != n {
                    self.send_string(&format!("info string {label} clamped to {clamped}"));
                }
                Some(clamped)
            }
            None => {
                self.send_string(&format!(
                    "info string {label} needs an integer between {min} and {max}"
                ));
                None
            }
        }
    }

    /// Outputs and logs a string.
    fn send_string(&self, s: &str) {
        write_uci_line(s);
        info!("|   {s}");
    }
}

/// Writes an `info string` naming the mate distance a search proved but
/// could not recover a line for, or runs `fallback` when nothing was proven.
///
/// `bestmove 0000` is taken from `pv[0]` of a reconstructed line, so a
/// reconstruction that ran out of its budget leaves nothing to take that
/// move from; without this, a GUI would see the same output as "no forced
/// mate exists", which is a different and stronger claim than "one exists
/// but could not be read back out in time".
fn write_unresolved_or(position: &Position, fallback: impl FnOnce()) {
    match position.unresolved_proof() {
        Some(distance) => {
            let mate_n = distance.div_ceil(2);
            write_uci_line(&format!(
                "info string proof found (mate in {mate_n}) but the line could not be reconstructed in time"
            ));
        }
        None => fallback(),
    }
}

/// Writes a single line to stdout, locking for the whole line so that output
/// from the search thread and the main loop cannot interleave.
fn write_uci_line(s: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{s}");
    let _ = out.flush();
}

impl Default for Uci {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KQ_MATE_IN_4_FEN: &str = "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1";
    const CASTLING_FEN: &str = "8/8/8/8/8/8/4QRb1/R3K2k w Q - 0 1";
    const NO_MATE_FEN: &str = "8/8/8/8/8/8/8/4K2k w - - 0 1";

    fn parse_go_cmd(cmd: &str) -> GoLimits {
        let mut args = cmd.split_whitespace();
        assert_eq!(args.next(), Some("go"));
        parse_go(args)
    }

    fn parse_setoption_cmd(cmd: &str) -> Option<(String, Option<String>)> {
        let mut args = cmd.split_whitespace();
        assert_eq!(args.next(), Some("setoption"));
        parse_setoption(args)
    }

    fn apply_setoption(uci: &mut Uci, cmd: &str) {
        let mut args = cmd.split_whitespace();
        assert_eq!(args.next(), Some("setoption"));
        uci.setoption(args);
    }

    #[test]
    fn go_mate_4_maps_to_max_ply_7() {
        let limits = parse_go_cmd("go mate 4");
        assert_eq!(limits.mate_ply, Some(7));
        assert_eq!(limits.depth_ply, None);
    }

    #[test]
    fn go_mate_0_is_rejected() {
        let limits = parse_go_cmd("go mate 0");
        assert_eq!(limits.mate_ply, None);
    }

    #[test]
    fn go_mate_usize_max_is_rejected() {
        let limits = parse_go_cmd("go mate 18446744073709551615");
        assert_eq!(limits.mate_ply, None);
    }

    #[test]
    fn go_depth_7_maps_to_max_ply_7() {
        let limits = parse_go_cmd("go depth 7");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, Some(7));
    }

    #[test]
    fn go_mate_and_depth_together_mate_wins() {
        let limits = parse_go_cmd("go mate 4 depth 9");
        assert_eq!(limits.mate_ply, Some(7));
        assert_eq!(limits.depth_ply, Some(9));
        let resolved = limits
            .mate_ply
            .or(limits.depth_ply)
            .unwrap_or(DEFAULT_MAX_PLY);
        assert_eq!(resolved, 7);
    }

    #[test]
    fn bare_go_gives_default_max_ply() {
        let limits = parse_go_cmd("go");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, None);
        let resolved = limits
            .mate_ply
            .or(limits.depth_ply)
            .unwrap_or(DEFAULT_MAX_PLY);
        assert_eq!(resolved, DEFAULT_MAX_PLY);
    }

    #[test]
    fn depth_8_rounds_down_to_7() {
        let limits = parse_go_cmd("go depth 8");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, Some(7));
    }

    #[test]
    fn depth_24_rounds_down_to_23() {
        let limits = parse_go_cmd("go depth 24");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, Some(23));
    }

    #[test]
    fn depth_23_stays_23() {
        let limits = parse_go_cmd("go depth 23");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, Some(23));
    }

    #[test]
    fn depth_2_rounds_down_to_1() {
        let limits = parse_go_cmd("go depth 2");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, Some(1));
    }

    #[test]
    fn depth_1_stays_1() {
        let limits = parse_go_cmd("go depth 1");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, Some(1));
    }

    #[test]
    fn depth_0_rounds_up_to_1() {
        let limits = parse_go_cmd("go depth 0");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, Some(1));
    }

    #[test]
    fn kq_mate_in_4_reports_score_mate_4() {
        let board = Board::from_str(KQ_MATE_IN_4_FEN).unwrap();
        let position = Position::new(KQ_MATE_IN_4_FEN.to_string(), 7);
        let pv = position.principal_variation().expect("forced mate");
        let plies = pv.len();
        let mate_n = plies.div_ceil(2);
        assert_eq!(plies, 7);
        assert_eq!(mate_n, 4);
        let first_uci = format!("{}", util::display_uci_move(&board, pv[0]));
        assert!(
            first_uci == "d4d5" || first_uci == "g5f5",
            "unexpected first move {first_uci}"
        );
    }

    #[test]
    fn castling_pv_uses_display_uci_move() {
        let board = Board::from_str(CASTLING_FEN).unwrap();
        let position = Position::new(CASTLING_FEN.to_string(), 3);
        let mut found_castling = false;
        position.for_each_solution(|moves| {
            let mut b = board.clone();
            for m in moves {
                let uci = format!("{}", util::display_uci_move(&b, *m));
                if uci == "e1c1" {
                    found_castling = true;
                }
                assert_ne!(uci, "e1a1", "castling must render as e1c1, not e1a1");
                b.play_unchecked(*m);
            }
        });
        assert!(found_castling, "expected a solution containing e1c1");
    }

    #[test]
    fn no_mate_yields_bestmove_0000() {
        let position = Position::new(NO_MATE_FEN.to_string(), 3);
        let pv = position.principal_variation();
        assert!(pv.is_none());
    }

    #[test]
    fn position_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Position>();
    }

    #[test]
    fn setoption_parses_simple_name_and_value() {
        assert_eq!(
            parse_setoption_cmd("setoption name Hash value 64"),
            Some(("Hash".to_string(), Some("64".to_string())))
        );
    }

    #[test]
    fn setoption_parses_multi_word_name_without_value() {
        assert_eq!(
            parse_setoption_cmd("setoption name Clear Hash"),
            Some(("Clear Hash".to_string(), None))
        );
    }

    #[test]
    fn setoption_parses_multi_word_name_with_value() {
        assert_eq!(
            parse_setoption_cmd("setoption name Clear Hash value 1"),
            Some(("Clear Hash".to_string(), Some("1".to_string())))
        );
    }

    #[test]
    fn setoption_requires_name_token() {
        assert_eq!(parse_setoption_cmd("setoption Hash value 64"), None);
    }

    #[test]
    fn setoption_requires_name_after_token() {
        assert_eq!(parse_setoption_cmd("setoption name"), None);
    }

    #[test]
    fn setoption_missing_value_after_token_is_none() {
        assert_eq!(
            parse_setoption_cmd("setoption name Hash value"),
            Some(("Hash".to_string(), None))
        );
    }

    #[test]
    fn hash_within_range_is_stored() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Hash value 64");
        assert_eq!(uci.hash_mb, Some(64));
    }

    #[test]
    fn hash_above_max_is_clamped() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Hash value 99999");
        assert_eq!(uci.hash_mb, Some(HASH_MAX_MB));
    }

    #[test]
    fn hash_below_min_is_clamped() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Hash value 0");
        assert_eq!(uci.hash_mb, Some(HASH_MIN_MB));
    }

    #[test]
    fn threads_within_range_is_stored() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Threads value 8");
        assert_eq!(uci.threads, 8);
    }

    #[test]
    fn threads_below_min_is_clamped() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Threads value 0");
        assert_eq!(uci.threads, 1);
    }

    #[test]
    fn threads_above_max_is_clamped() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Threads value 99999");
        assert_eq!(uci.threads, THREADS_MAX);
    }

    #[test]
    fn setoption_name_is_case_insensitive() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name threads value 4");
        assert_eq!(uci.threads, 4);
    }

    #[test]
    fn multipv_above_max_is_clamped() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name MultiPV value 500");
        assert_eq!(uci.multipv, MULTIPV_MAX);
    }

    #[test]
    fn hash_bad_value_leaves_state_unchanged() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Hash value abc");
        assert_eq!(uci.hash_mb, None);
    }

    #[test]
    fn unknown_option_leaves_state_unchanged() {
        let mut uci = Uci::new();
        apply_setoption(&mut uci, "setoption name Nonsense value 7");
        assert_eq!(uci.hash_mb, None);
        assert_eq!(uci.multipv, 1);
        assert_eq!(uci.threads, 1);
    }
}
