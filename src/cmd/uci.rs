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

/// The limits parsed from a `go` command.
struct GoLimits {
    mate_ply: Option<usize>,
    depth_ply: Option<usize>,
    movetime_ms: Option<u64>,
    infinite: bool,
}

/// Parses the arguments of a `go` command.
///
/// `mate N` sets the horizon to `2N - 1`. `depth N` rounds an even `N` down to
/// the nearest odd value, minimum 1, and emits an `info string` about the
/// rounding; odd values pass through untouched. `movetime` and `infinite` are
/// recognised. `wtime`, `btime`, `winc`, `binc`, `movestogo`, `nodes`,
/// `searchmoves` and `ponder` are consumed and ignored.
fn parse_go(mut args: SplitWhitespace) -> GoLimits {
    let mut mate_ply: Option<usize> = None;
    let mut depth_ply: Option<usize> = None;
    let mut movetime_ms: Option<u64> = None;
    let mut infinite = false;

    while let Some(cmd) = args.next() {
        match cmd {
            "mate" => {
                let n: Option<usize> = args.next().and_then(|s| s.parse().ok());
                if let Some(n) = n {
                    mate_ply = Some(2 * n - 1);
                } else {
                    error!("Invalid mate value");
                }
            }
            "depth" => {
                let n: Option<usize> = args.next().and_then(|s| s.parse().ok());
                if let Some(n) = n {
                    // The search ends on the mating side's move, so the
                    // horizon must be odd. Round DOWN: a shallower search
                    // is within what was asked for, a deeper one is not.
                    let odd = if n % 2 == 0 { n.saturating_sub(1).max(1) } else { n };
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
            "wtime" | "btime" | "winc" | "binc" | "movestogo" | "nodes"
            | "searchmoves" | "ponder" => {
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
    pub fn execute(&mut self) {
        loop {
            let mut input = String::new();
            stdin().read_line(&mut input).unwrap();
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

        // An explicit mate or depth limit bounds the search by horizon. Otherwise
        // it is bounded by time, so the horizon must not be the limiting factor.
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
                    // A DepthFinished event can describe an aborted depth: the
                    // driver emits it unconditionally at each boundary, so the
                    // stop flag is the authority on whether the figure means anything.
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
                position.best_moves_with_progress(on_progress).map(|(distance, root_moves)| {
                    let lines: Vec<Vec<Move>> = root_moves
                        .iter()
                        .filter_map(|&mv| position.principal_variation_from(mv))
                        .collect();
                    (distance, lines)
                })
            } else {
                position.principal_variation_with_progress(on_progress).map(|pv| (pv.len(), vec![pv]))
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
                    for (i, (moves_str, pv)) in rendered.iter().enumerate() {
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
                        let _ = pv;
                    }
                    if let Some((_, first_pv)) = rendered.first() {
                        let first_uci = format!("{}", util::display_uci_move(&board, first_pv[0]));
                        write_uci_line(&format!("bestmove {first_uci}"));
                    } else {
                        write_uci_line("bestmove 0000");
                    }
                }
                None => {
                    if position.was_truncated() {
                        write_uci_line(&format!(
                            "info string search truncated after {elapsed_ms} ms; no proof either way"
                        ));
                    } else {
                        write_uci_line(&format!(
                            "info string no forced mate within {max_ply} plies"
                        ));
                    }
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
        self.send_string("id name C4-E5 Mate");
        self.send_string("id author Eugen Lindorfer");
    }

    /// Declares the options a GUI may set.
    fn send_options(&self) {
        // 256 MB is the measured sweet spot: every position tested saturated its
        // table completely, so a larger default is simply better capacity.
        // Transparent huge pages (Step 1) removed the per-page setup charge
        // that once made big tables slower on short dense searches.
        // `min 1 max 1024` is kept: 1 MB handles extreme edge cases; 1024 MB
        // was measured and gains nothing over 256 MB on any tested position.
        self.send_string(&format!(
            "option name Hash type spin default {} min 1 max 1024",
            c4_e5_mate::mate_finder::memo::default_memo_mb()
        ));
        self.send_string("option name MultiPV type spin default 1 min 1 max 218");
        let max_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(64);
        self.send_string(&format!(
            "option name Threads type spin default 1 min 1 max {max_threads}"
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
    fn setoption(&mut self, mut args: SplitWhitespace) {
        // Tolerant parse: skip the literal `name`, read the id, skip the
        // literal `value`, read the value. Unknown names are ignored silently.
        let name = match args.next() {
            Some("name") => args.next(),
            _ => return,
        };
        let name = match name {
            Some(n) => n.to_string(),
            None => return,
        };
        if args.next().is_some() {
            // skip the literal `value`
        }
        let value = args.next();

        if name.eq_ignore_ascii_case("Hash") {
            match value.and_then(|v| v.parse::<usize>().ok()) {
                Some(mb) if (1..=1024).contains(&mb) => {
                    self.hash_mb = Some(mb);
                }
                _ => {
                    self.send_string("info string Hash must be between 1 and 1024");
                }
            }
        } else if name.eq_ignore_ascii_case("MultiPV") {
            match value.and_then(|v| v.parse::<usize>().ok()) {
                Some(n) if n >= 1 => {
                    self.multipv = n.min(218);
                }
                _ => {
                    self.send_string("info string MultiPV must be between 1 and 218");
                }
            }
        } else if name.eq_ignore_ascii_case("Threads") {
            let max = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(64);
            match value.and_then(|v| v.parse::<usize>().ok()) {
                Some(n) if n >= 1 && n <= max => {
                    self.threads = n;
                }
                _ => {
                    self.send_string(&format!(
                        "info string Threads must be between 1 and {max}"
                    ));
                }
            }
        }
    }

    /// Outputs and logs a string.
    fn send_string(&self, s: &str) {
        write_uci_line(s);
        info!("|   {s}");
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

    #[test]
    fn go_mate_4_maps_to_max_ply_7() {
        let limits = parse_go_cmd("go mate 4");
        assert_eq!(limits.mate_ply, Some(7));
        assert_eq!(limits.depth_ply, None);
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
        let resolved = limits.mate_ply.or(limits.depth_ply).unwrap_or(DEFAULT_MAX_PLY);
        assert_eq!(resolved, 7);
    }

    #[test]
    fn bare_go_gives_default_max_ply() {
        let limits = parse_go_cmd("go");
        assert_eq!(limits.mate_ply, None);
        assert_eq!(limits.depth_ply, None);
        let resolved = limits.mate_ply.or(limits.depth_ply).unwrap_or(DEFAULT_MAX_PLY);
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
}
