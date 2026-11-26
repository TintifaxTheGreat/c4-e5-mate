use cozy_chess::{
    get_bishop_moves, get_knight_moves, get_pawn_attacks, get_rook_moves, BitBoard, Board, Piece,
    Rank, Square,
};
#[cfg(debug_assertions)]
use cozy_chess::{GameStatus, Move};

/// The two masks whose union contains every check-giving move for the side to
/// move.
///
/// A move is retained when its destination lies in `dests` or its source lies
/// in `sources`. The masks are deliberately a superset: omitting a checking
/// move loses a mate, while including a quiet move costs one wasted `status()`
/// test.
pub(crate) struct CheckMasks {
    pub(crate) dests: BitBoard,
    pub(crate) sources: BitBoard,
}

/// Computes a superset of the check-giving moves for the side to move.
///
/// `dests` holds every square from which the enemy king could be attacked:
/// knight moves, bishop and rook rays (which also cover a queen), and the
/// squares from which a pawn of the moving colour attacks the king. `sources`
/// holds moves taken wholesale: own pieces visible from the king along a ray,
/// own pawns on their seventh rank, the own king (for castling, where the rook
/// delivers the check), and own pawns that can capture en passant.
///
/// The two rules together are a superset even though `dests` uses the current
/// occupancy. If a slider moves to a square and checks along a ray that is
/// clear only after the move, the only piece whose departure the move can
/// account for is the mover itself. The mover therefore stood on that ray
/// between its destination and the king, so its source square was visible from
/// the king and is in `sources`. Such a move is taken wholesale even though
/// `dests` misses it, so no checking move escapes both rules. Using the empty
/// board would also be sound but would mark about 35 of 64 squares and erase
/// most of the saving.
pub(crate) fn check_masks(board: &Board) -> CheckMasks {
    let side = board.side_to_move();
    let king = board.king(!side);
    let occupied = board.occupied();

    let rays = get_bishop_moves(king, occupied) | get_rook_moves(king, occupied);
    let dests = get_knight_moves(king) | rays | get_pawn_attacks(king, !side);

    let own_pawns = board.colored_pieces(side, Piece::Pawn);
    let mut sources = rays & board.colors(side);
    sources |= own_pawns & Rank::Seventh.relative_to(side).bitboard();
    sources |= board.king(side).bitboard();
    if let Some(file) = board.en_passant() {
        let ep_square = Square::new(file, Rank::Sixth.relative_to(side));
        sources |= own_pawns & get_pawn_attacks(ep_square, !side);
    }

    CheckMasks { dests, sources }
}

/// Checks that masked generation finds the same mating moves as full
/// generation at a final mating ply.
///
/// The superset argument is the whole justification for skipping moves, and
/// arguments have been wrong in this project before. Running this at every
/// `remaining == 1` node with check-only generation enabled turns the proof
/// into a property checked across a wide sweep. The release path compiles this
/// out, so it costs nothing there.
#[cfg(debug_assertions)]
pub(crate) fn validate_check_gen(board: &Board) {
    fn delivers_mate(board: &Board, mv: Move) -> bool {
        let mut child = board.clone();
        child.play_unchecked(mv);
        matches!(child.status(), GameStatus::Won)
    }

    fn mating_moves(board: &Board, masks: Option<CheckMasks>) -> Vec<String> {
        let mut mates = Vec::new();
        match masks {
            None => board.generate_moves(|moves| {
                for mv in moves {
                    if delivers_mate(board, mv) {
                        mates.push(mv.to_string());
                    }
                }
                false
            }),
            Some(masks) => {
                board.generate_moves_for(masks.sources, |moves| {
                    for mv in moves {
                        if delivers_mate(board, mv) {
                            mates.push(mv.to_string());
                        }
                    }
                    false
                });
                board.generate_moves_for(!masks.sources, |mut moves| {
                    moves.to &= masks.dests;
                    for mv in moves {
                        if delivers_mate(board, mv) {
                            mates.push(mv.to_string());
                        }
                    }
                    false
                });
                false
            }
        };
        mates.sort();
        mates
    }

    let full = mating_moves(board, None);
    let masked = mating_moves(board, Some(check_masks(board)));
    assert_eq!(
        full, masked,
        "check-only generation changed the mating moves"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FENs paired with a checking move that exercises the intended
    /// phenomenon: direct checks by knight, bishop, rook, queen and pawn, a
    /// discovered check by a rook and by a bishop, a knight and a queen
    /// promotion, castling where the rook checks, an en-passant capture that
    /// discovers a rank check, and a king move that discovers a check. The last
    /// two repeat the promotion and en-passant cases with Black to move, so the
    /// colour-relative ranks are exercised in both directions.
    const CHECKING_CASES: [(&str, &str); 14] = [
        ("4k3/8/8/8/4N3/8/8/K7 w - - 0 1", "e4d6"),
        ("4k3/8/8/8/6B1/8/8/K7 w - - 0 1", "g4h5"),
        ("4k3/8/8/8/8/8/8/R6K w - - 0 1", "a1a8"),
        ("4k3/8/8/8/8/8/8/Q6K w - - 0 1", "a1a8"),
        ("4k3/8/3P4/8/8/8/8/K7 w - - 0 1", "d6d7"),
        ("4k3/8/8/8/4N3/8/8/4R2K w - - 0 1", "e4c5"),
        ("7k/8/8/8/3N4/8/8/B6K w - - 0 1", "d4f5"),
        ("8/3P4/4k3/8/8/8/8/K7 w - - 0 1", "d7d8n"),
        ("8/3Pk3/8/8/8/8/8/K7 w - - 0 1", "d7d8q"),
        ("8/8/8/8/8/8/4QRb1/R3K2k w Q - 0 1", "e1c1"),
        ("8/8/8/R2pP2k/8/8/8/K7 w - d6 0 1", "e5d6"),
        ("4k3/8/8/8/4K3/8/8/4R3 w - - 0 1", "e4d4"),
        ("k7/8/8/8/8/8/3pK3/8 b - - 0 1", "d2d1q"),
        ("k7/8/8/8/r2Pp2K/8/8/8 b - d3 0 1", "e4d3"),
    ];

    /// A bare-kings position has no checking move, so the helper must report
    /// none.
    const NO_CHECK_FEN: &str = "4k3/8/8/8/8/8/8/4K3 w - - 0 1";

    /// Returns the legal checking moves in `fen` as UCI strings, asserting
    /// that `check_masks` retains every one of them.
    fn checking_moves(fen: &str) -> Vec<String> {
        let board: Board = fen.parse().expect("valid FEN");
        let masks = check_masks(&board);
        let mut checking = Vec::new();
        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play(mv);
                if !child.checkers().is_empty() {
                    assert!(
                        masks.sources.has(mv.from) || masks.dests.has(mv.to),
                        "{fen}: checking move {mv} escaped the masks"
                    );
                    checking.push(cozy_chess::util::display_uci_move(&board, mv).to_string());
                }
            }
            false
        });
        checking
    }

    #[test]
    fn check_masks_cover_every_checking_move() {
        for (fen, expected) in CHECKING_CASES {
            let checking = checking_moves(fen);
            assert!(
                checking.iter().any(|mv| mv == expected),
                "{fen}: expected checking move {expected}, found {checking:?}"
            );
        }
    }

    #[test]
    fn check_masks_are_harmless_without_a_check() {
        assert!(checking_moves(NO_CHECK_FEN).is_empty());
    }
}
