//! Lenient EPD parser for mate-track style files.
//!
//! The files hold one record per line: a four-field FEN (board, side to move,
//! castling, en passant) followed by `;`-separated opcodes. The opcodes of
//! interest are `bm #N` (mate in N moves for the side to move; negative N
//! means the side to move is mated) and `PV:` (a principal variation in UCI
//! notation). Any other opcode (`ep`, `00:00`, `id`, …) is ignored.

use std::error::Error;
use std::fmt;
use std::path::Path;
use std::str::FromStr;

use crate::mate_finder::fen::normalise;
use cozy_chess::{Board, Move};

/// One parsed EPD record.
pub struct EpdEntry {
    /// Six-field FEN, ready for `Position::new` (` 0 1` appended).
    pub fen: String,
    /// Value of the `bm #N` opcode. Negative means the side to move is mated.
    pub mate_in: Option<i32>,
    /// Moves of the `PV` opcode in UCI notation; empty when absent.
    pub pv: Vec<String>,
}

/// An error found while parsing an EPD line.
#[derive(Debug)]
pub struct EpdError {
    /// 1-based line number the error was found on, or 0 when unknown.
    pub line: usize,
    /// Human-readable reason.
    pub reason: String,
}

impl fmt::Display for EpdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.reason)
        } else {
            write!(f, "line {}: {}", self.line, self.reason)
        }
    }
}

impl Error for EpdError {}

/// Parse a single EPD line.
///
/// The first four whitespace-separated tokens are taken as the position and
/// validated as a FEN (with ` 0 1` appended to the four-field form). The
/// remainder is the opcode section, split on `;`.
pub fn parse_line(line: &str) -> Result<EpdEntry, EpdError> {
    parse_line_at(line, 0)
}

/// Parse every record in an EPD file.
///
/// Blank lines and lines starting with `#` are skipped. A line that fails to
/// parse is an `EpdError` carrying its 1-based line number.
pub fn parse_file(path: &Path) -> Result<Vec<EpdEntry>, EpdError> {
    let content = std::fs::read_to_string(path).map_err(|e| EpdError {
        line: 0,
        reason: format!("cannot read {}: {}", path.display(), e),
    })?;
    let mut entries = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        entries.push(parse_line_at(trimmed, idx + 1)?);
    }
    Ok(entries)
}

fn parse_line_at(line: &str, line_no: usize) -> Result<EpdEntry, EpdError> {
    let err = |reason: String| EpdError {
        line: line_no,
        reason,
    };

    let mut tokens = line.split_whitespace();
    let mut fen_parts: Vec<&str> = Vec::with_capacity(4);
    for _ in 0..4 {
        match tokens.next() {
            Some(t) => fen_parts.push(t),
            None => {
                return Err(err(format!(
                    "expected 4 FEN fields, found {}",
                    fen_parts.len()
                )))
            }
        }
    }
    let rest = tokens.collect::<Vec<_>>().join(" ");
    let fen = normalise(&fen_parts.join(" ")).map_err(|e| err(e.reason))?;

    let mut mate_in: Option<i32> = None;
    let mut pv: Vec<String> = Vec::new();
    for chunk in rest.split(';') {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            continue;
        }
        let mut parts = chunk.split_whitespace();
        let key = parts.next().unwrap_or("");
        let key = key.strip_suffix(':').unwrap_or(key);
        let value = parts.collect::<Vec<_>>().join(" ");
        match key {
            "bm" => {
                let n = value
                    .strip_prefix('#')
                    .unwrap_or(&value)
                    .parse::<i32>()
                    .map_err(|_| err(format!("unparseable bm value: {}", value)))?;
                mate_in = Some(n);
            }
            "PV" => {
                pv = value.split_whitespace().map(String::from).collect();
            }
            _ => {}
        }
    }

    Ok(EpdEntry { fen, mate_in, pv })
}

/// Standard two-square castling notation, mapped to the king-takes-own-rook
/// form that `cozy-chess` uses (Chess960 convention).
const CASTLE_ALIASES: [(&str, &str); 4] = [
    ("e1g1", "e1h1"),
    ("e1c1", "e1a1"),
    ("e8g8", "e8h8"),
    ("e8c8", "e8a8"),
];

/// Resolve an EPD principal variation into engine `Move`s.
///
/// Starting from the board of `fen`, each PV token is matched against the
/// legal moves of the current position. EPD uses standard two-square castling
/// (`e1g1`) while `cozy-chess` encodes castling as king-takes-own-rook
/// (`e1h1`), so a token that matches no legal move is retried against its
/// aliased form. The accepted move is played and the board advanced.
///
/// Returns `None` if the FEN does not parse or a token cannot be resolved to a
/// legal move at its point in the line.
pub fn resolve_pv(fen: &str, pv: &[String]) -> Option<Vec<Move>> {
    let mut board = Board::from_str(fen).ok()?;
    let mut moves = Vec::with_capacity(pv.len());
    for token in pv {
        let mut found: Option<Move> = None;
        board.generate_moves(|pm| {
            for m in pm {
                if m.to_string() == *token {
                    found = Some(m);
                    return true;
                }
            }
            false
        });
        let mv = found.or_else(|| {
            CASTLE_ALIASES
                .iter()
                .find(|(std, _)| *std == token.as_str())
                .map(|(_, alias)| alias.parse::<Move>().unwrap())
                .filter(|m| board.is_legal(*m))
        })?;
        board.play_unchecked(mv);
        moves.push(mv);
    }
    Some(moves)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_en_passant_line() {
        let line = "5K2/8/2qk4/2nPp3/3r4/6B1/B7/3R4 w - e6 bm #1; PV: d5e6;";
        let entry = parse_line(line).expect("line should parse");
        assert_eq!(entry.fen, "5K2/8/2qk4/2nPp3/3r4/6B1/B7/3R4 w - e6 0 1");
        assert_eq!(entry.mate_in, Some(1));
        assert_eq!(entry.pv, vec!["d5e6".to_string()]);
    }

    #[test]
    fn parses_multi_move_pv() {
        let line = "2brrb2/8/p7/7Q/1p1kpPp1/1P1pN1K1/3P4/8 w - - bm #2; PV: h5a5 c8d7 a5d5;";
        let entry = parse_line(line).expect("line should parse");
        assert_eq!(
            entry.fen,
            "2brrb2/8/p7/7Q/1p1kpPp1/1P1pN1K1/3P4/8 w - - 0 1"
        );
        assert_eq!(entry.mate_in, Some(2));
        assert_eq!(
            entry.pv,
            vec!["h5a5".to_string(), "c8d7".to_string(), "a5d5".to_string()]
        );
    }

    #[test]
    fn parses_negative_mate_in() {
        let line = "3r4/3N2kr/1p6/pBpn1p2/Q2PR1p1/P7/1P4P1/2q3K1 w - - bm #-5; PV: a4d1 c1d1;";
        let entry = parse_line(line).expect("line should parse");
        assert_eq!(entry.mate_in, Some(-5));
        assert_eq!(entry.pv, vec!["a4d1".to_string(), "c1d1".to_string()]);
    }

    #[test]
    fn parses_line_without_pv() {
        let line = "6B1/k5b1/6N1/p3pBpP/Pp1pPp1p/1P1P1P1P/7K/r7 w - - bm #119;";
        let entry = parse_line(line).expect("line should parse");
        assert_eq!(entry.mate_in, Some(119));
        assert!(entry.pv.is_empty());
    }

    #[test]
    fn ignores_unknown_opcodes() {
        let line = "5K2/8/2qk4/2nPp3/3r4/6B1/B7/3R4 w - e6 bm #1; ep; 00:00;";
        let entry = parse_line(line).expect("line should parse");
        assert_eq!(entry.mate_in, Some(1));
        assert!(entry.pv.is_empty());
    }

    #[test]
    fn rejects_garbage_board() {
        let line = "zzzzzzzz/8/8/8/8/8/4K2 w - - bm #1;";
        assert!(parse_line(line).is_err());
    }

    #[test]
    fn four_field_fen_normalises_to_six_field() {
        let line = "8/4k3/8/6K1/3Q4/8/8/8 w - - bm #4; PV: d4d5 e7f8 d5d7 f8g8 g5f6 g8f8 d7f7;";
        let entry = parse_line(line).expect("line should parse");
        assert_eq!(entry.fen, "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1");
        assert_eq!(entry.mate_in, Some(4));
        assert_eq!(
            entry.pv,
            vec![
                "d4d5".to_string(),
                "e7f8".to_string(),
                "d5d7".to_string(),
                "f8g8".to_string(),
                "g5f6".to_string(),
                "g8f8".to_string(),
                "d7f7".to_string()
            ]
        );
    }

    #[test]
    fn four_field_boundary_does_not_swallow_opcodes() {
        let line = "8/4k3/8/6K1/3Q4/8/8/8 w - - bm #4; PV: d4d5;";
        let entry = parse_line(line).expect("line should parse");
        assert_eq!(entry.fen, "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1");
        assert_eq!(entry.mate_in, Some(4));
        assert_eq!(entry.pv, vec!["d4d5".to_string()]);
    }

    #[test]
    fn resolves_castling_pv() {
        let fen = "8/8/8/8/8/8/4QRb1/R3K2k w Q - 0 1";
        let pv = vec!["e2e4".to_string(), "g2e4".to_string(), "e1c1".to_string()];
        let moves = resolve_pv(fen, &pv).expect("pv should resolve");
        assert_eq!(moves.len(), 3);
        let board = Board::from_str(fen).unwrap();
        let mut engine_castle = None;
        board.generate_moves(|pm| {
            for m in pm {
                if m.to_string() == "e1a1" {
                    engine_castle = Some(m);
                    return true;
                }
            }
            false
        });
        assert_eq!(
            moves[2],
            engine_castle.expect("engine castling move should be legal")
        );
    }
}
