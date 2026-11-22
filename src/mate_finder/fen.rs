//! FEN normalisation: pads a FEN with missing trailing fields into the
//! six-field form that `cozy_chess::Board::from_str` requires.
//!
//! Fields are padded by position, never by inspecting content. Castling is
//! inferred from piece placement (maximal rights); en passant defaults to `-`;
//! halfmove and fullmove default to `0` and `1`.

use std::error::Error;
use std::fmt;
use std::str::FromStr;

use cozy_chess::{Board, Color, Piece, Square};

/// An error found while normalising a FEN.
#[derive(Debug)]
pub struct FenError {
    /// Human-readable reason.
    pub reason: String,
}

impl fmt::Display for FenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.reason)
    }
}

impl Error for FenError {}

/// Normalises a FEN that may omit trailing fields into the six-field form.
///
/// Fewer than two fields is an error; more than six is an error. A six-field
/// input is returned byte-identical. The result is validated with
/// `Board::from_str`; a parse failure is returned as a `FenError` rather than
/// retried with a different castling value.
pub fn normalise(input: &str) -> Result<String, FenError> {
    let fields: Vec<&str> = input.split_whitespace().collect();
    if fields.len() < 2 {
        return Err(FenError {
            reason: format!("expected at least 2 FEN fields, found {}", fields.len()),
        });
    }
    if fields.len() > 6 {
        return Err(FenError {
            reason: format!("expected at most 6 FEN fields, found {}", fields.len()),
        });
    }

    let result = match fields.len() {
        2 => format!(
            "{} {} {} - 0 1",
            fields[0],
            fields[1],
            infer_castling(fields[0], fields[1])?
        ),
        3 => format!("{} {} {} - 0 1", fields[0], fields[1], fields[2]),
        4 => format!(
            "{} {} {} {} 0 1",
            fields[0], fields[1], fields[2], fields[3]
        ),
        5 => format!(
            "{} {} {} {} {} 1",
            fields[0], fields[1], fields[2], fields[3], fields[4]
        ),
        6 => fields.join(" "),
        _ => unreachable!(),
    };

    Board::from_str(&result).map_err(|e| FenError {
        reason: format!("invalid FEN: {}", e),
    })?;

    Ok(result)
}

/// True when the square holds the given piece of the given colour.
fn has_piece(board: &Board, square: Square, piece: Piece, color: Color) -> bool {
    board.piece_on(square) == Some(piece) && board.color_on(square) == Some(color)
}

/// Infers castling rights from piece placement, granting only what the
/// position permits. The probe uses the actual side-to-move field so that
/// positions where the side not to move is in check are handled correctly.
/// A probe failure is propagated: a placement that cannot parse without
/// castling rights cannot parse with them either.
fn infer_castling(board: &str, side: &str) -> Result<String, FenError> {
    let parsed = Board::from_str(&format!("{} {} - - 0 1", board, side)).map_err(|e| FenError {
        reason: format!("invalid FEN: {}", e),
    })?;

    let mut s = String::new();
    if has_piece(&parsed, Square::E1, Piece::King, Color::White) {
        if has_piece(&parsed, Square::H1, Piece::Rook, Color::White) {
            s.push('K');
        }
        if has_piece(&parsed, Square::A1, Piece::Rook, Color::White) {
            s.push('Q');
        }
    }
    if has_piece(&parsed, Square::E8, Piece::King, Color::Black) {
        if has_piece(&parsed, Square::H8, Piece::Rook, Color::Black) {
            s.push('k');
        }
        if has_piece(&parsed, Square::A8, Piece::Rook, Color::Black) {
            s.push('q');
        }
    }
    Ok(if s.is_empty() { "-".to_string() } else { s })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_field_worked_example() {
        let input = "6r1/p3p1rk/1p1pPp1p/q3n2R/4P3/3BR2P/PPP2QP1/7K w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(
            result,
            "6r1/p3p1rk/1p1pPp1p/q3n2R/4P3/3BR2P/PPP2QP1/7K w - - 0 1"
        );
    }

    #[test]
    fn start_position_infers_full_castling() {
        let input = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(
            result,
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
        );
    }

    #[test]
    fn queen_side_only_castling() {
        let input = "8/8/8/8/8/8/4QRb1/R3K2k w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "8/8/8/8/8/8/4QRb1/R3K2k w Q - 0 1");
    }

    #[test]
    fn king_on_e1_no_rooks_gives_dash() {
        let input = "7k/8/8/8/8/8/8/4K3 w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "7k/8/8/8/8/8/8/4K3 w - - 0 1");
    }

    #[test]
    fn four_field_epd_preserves_castling() {
        let input = "8/8/8/8/8/8/4QRb1/R3K2k w Q -";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "8/8/8/8/8/8/4QRb1/R3K2k w Q - 0 1");
    }

    #[test]
    fn five_field_preserves_en_passant() {
        let input = "8/8/8/8/8/8/4QRb1/R3K2k w Q - 0";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "8/8/8/8/8/8/4QRb1/R3K2k w Q - 0 1");
    }

    #[test]
    fn colour_blind_probe_is_rejected() {
        let input = "8/8/8/8/8/8/K7/4k2r w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "8/8/8/8/8/8/K7/4k2r w - - 0 1");
    }

    #[test]
    fn black_to_move_in_check_keeps_white_castling() {
        let input = "7k/8/8/8/8/8/7Q/4K2R b";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "7k/8/8/8/8/8/7Q/4K2R b K - 0 1");
    }

    #[test]
    fn both_colours_castling_inferred() {
        let input = "4k2r/8/8/8/8/8/8/4K2R w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "4k2r/8/8/8/8/8/8/4K2R w Kk - 0 1");
    }

    #[test]
    fn black_queen_side_only() {
        let input = "r3k3/8/8/8/8/8/8/4K3 w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "r3k3/8/8/8/8/8/8/4K3 w q - 0 1");
    }

    #[test]
    fn own_colour_non_king_rook_grants_nothing() {
        let input = "7k/8/8/4K3/8/8/8/4Q2B w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "7k/8/8/4K3/8/8/8/4Q2B w - - 0 1");
    }

    #[test]
    fn corner_squares_judged_independently() {
        let input = "7k/8/8/8/8/8/8/R3KB1B w";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, "7k/8/8/8/8/8/8/R3KB1B w Q - 0 1");
    }

    #[test]
    fn six_field_passthrough_is_byte_identical() {
        let input = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let result = normalise(input).expect("should normalise");
        assert_eq!(result, input);
    }

    #[test]
    fn one_field_is_an_error() {
        let result = normalise("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR");
        assert!(result.is_err());
    }

    #[test]
    fn seven_fields_is_an_error() {
        let result = normalise("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1 extra");
        assert!(result.is_err());
    }

    #[test]
    fn unparseable_placement_is_an_error() {
        let result = normalise("zzzzzzzz/8/8/8/8/8/8/8 w");
        assert!(result.is_err());
    }

    #[test]
    fn irregular_whitespace_is_tolerated() {
        let input = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR  w  KQkq  -  0  1";
        let result = normalise(input).expect("should normalise");
        assert_eq!(
            result,
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
        );
    }
}
