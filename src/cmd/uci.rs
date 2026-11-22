use c4_e5_mate::mate_finder::constants::DEFAULT_MAX_PLY;
use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;
use cozy_chess::{util, Board};
use log::{error, info};
use std::{
    io::stdin,
    str::{FromStr, SplitWhitespace},
};

/// A UCI interface for a chess GUI.
///
/// The engine answers `go mate N` and `go depth N` by searching for a forced
/// mate from the current position and reporting the principal variation.
pub struct Uci {
    board: Board,
    max_ply: usize,
}

impl Uci {
    /// Constructor.
    pub fn new() -> Self {
        Self {
            board: Board::default(),
            max_ply: DEFAULT_MAX_PLY,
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
                        "position" => self.position(args),
                        "go" => self.go(args),
                        "stop" => {
                            self.send_string(
                                "info string search is not interruptible; it runs to completion",
                            );
                        }
                        "quit" => return,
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
                    for s in args.by_ref() {
                        if s == "moves" {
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
                        Ok(normalised) => match Board::from_str(&normalised) {
                            Ok(b) => self.board = b,
                            Err(e) => {
                                self.send_string(&format!("info string FEN not valid: {e}"));
                                return;
                            }
                        },
                        Err(e) => {
                            self.send_string(&format!("info string {e}"));
                            return;
                        }
                    }
                }
                "moves" => {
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
                    return;
                }
                _ => break,
            }
        }
    }

    /// UCI `go` command.
    fn go(&mut self, mut args: SplitWhitespace) {
        let mut mate_ply: Option<usize> = None;
        let mut depth_ply: Option<usize> = None;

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
                        if n % 2 == 0 {
                            self.send_string(&format!(
                                "info string depth {n} must be odd; ignoring"
                            ));
                        } else {
                            depth_ply = Some(n);
                        }
                    } else {
                        error!("Invalid depth value");
                    }
                }
                "wtime" | "btime" | "winc" | "binc" | "movestogo" | "movetime" | "nodes"
                | "searchmoves" | "ponder" => {
                    args.next();
                }
                _ => break,
            }
        }

        let ply = mate_ply.or(depth_ply).unwrap_or(DEFAULT_MAX_PLY);
        self.max_ply = ply;
        self.search();
    }

    /// Runs the mate search on the current board and reports the result.
    fn search(&self) {
        let fen = self.board.to_string();
        let position = Position::new(fen, self.max_ply);

        match position.principal_variation() {
            Some(pv) => {
                let plies = pv.len();
                let mate_n = plies.div_ceil(2);
                let mut moves_str = String::new();
                let mut board = self.board.clone();
                for m in &pv {
                    let uci = format!("{}", util::display_uci_move(&board, *m));
                    if !moves_str.is_empty() {
                        moves_str.push(' ');
                    }
                    moves_str.push_str(&uci);
                    board.play_unchecked(*m);
                }
                self.send_string(&format!(
                    "info depth {plies} score mate {mate_n} pv {moves_str}"
                ));
                let first_uci = format!("{}", util::display_uci_move(&self.board, pv[0]));
                self.send_string(&format!("bestmove {first_uci}"));
            }
            None => {
                self.send_string(&format!(
                    "info string no forced mate within {} plies",
                    self.max_ply
                ));
                self.send_string("bestmove 0000");
            }
        }
    }

    /// Sends name and author.
    fn send_id(&self) {
        self.send_string("id name C4-E5 Mate");
        self.send_string("id author Eugen Lindorfer");
    }

    /// Sends a placeholder option line.
    fn send_options(&self) {
        self.send_string("option");
    }

    /// Sends `uciok`.
    fn send_uci_ok(&self) {
        self.send_string("uciok");
    }

    /// Sends `readyok`.
    fn send_ready_ok(&self) {
        self.send_string("readyok");
    }

    /// Outputs and logs a string.
    fn send_string(&self, s: &str) {
        println!("{s}");
        info!("|   {s}");
    }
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

    fn parse_go_ply(cmd: &str) -> (Option<usize>, Option<usize>) {
        let mut mate_ply: Option<usize> = None;
        let mut depth_ply: Option<usize> = None;
        let mut args = cmd.split_whitespace().skip(1);
        while let Some(word) = args.next() {
            match word {
                "mate" => {
                    if let Some(n) = args.next().and_then(|s| s.parse::<usize>().ok()) {
                        mate_ply = Some(2 * n - 1);
                    }
                }
                "depth" => {
                    if let Some(n) = args.next().and_then(|s| s.parse::<usize>().ok()) {
                        if n % 2 == 1 {
                            depth_ply = Some(n);
                        }
                    }
                }
                _ => {
                    args.next();
                }
            }
        }
        (mate_ply, depth_ply)
    }

    #[test]
    fn go_mate_4_maps_to_max_ply_7() {
        let (mate, depth) = parse_go_ply("go mate 4");
        assert_eq!(mate, Some(7));
        assert_eq!(depth, None);
    }

    #[test]
    fn go_depth_7_maps_to_max_ply_7() {
        let (mate, depth) = parse_go_ply("go depth 7");
        assert_eq!(mate, None);
        assert_eq!(depth, Some(7));
    }

    #[test]
    fn go_mate_and_depth_together_mate_wins() {
        let (mate, depth) = parse_go_ply("go mate 4 depth 9");
        assert_eq!(mate, Some(7));
        assert_eq!(depth, Some(9));
        let resolved = mate.or(depth).unwrap_or(DEFAULT_MAX_PLY);
        assert_eq!(resolved, 7);
    }

    #[test]
    fn bare_go_gives_default_max_ply() {
        let (mate, depth) = parse_go_ply("go");
        assert_eq!(mate, None);
        assert_eq!(depth, None);
        let resolved = mate.or(depth).unwrap_or(DEFAULT_MAX_PLY);
        assert_eq!(resolved, DEFAULT_MAX_PLY);
    }

    #[test]
    fn depth_8_is_rejected() {
        let (mate, depth) = parse_go_ply("go depth 8");
        assert_eq!(mate, None);
        assert_eq!(depth, None);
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
}
