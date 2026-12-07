use cozy_chess::{
    BitBoard, Board, Piece, Rank, Square, get_bishop_moves, get_knight_moves, get_pawn_attacks,
    get_rook_moves,
};
#[cfg(debug_assertions)]
use cozy_chess::{GameStatus, Move};

/// The two masks whose union contains every check-giving move for the
/// side to move. A move is retained when its destination lies in `dests`
/// or its source lies in `sources`. The masks are deliberately a
/// superset: omitting a checking move loses a mate; including a quiet
/// move costs one wasted `status()` test.
pub(crate) struct CheckMasks {
    pub(crate) dests: BitBoard,
    pub(crate) sources: BitBoard,
}

/// Computes a superset of the check-giving moves for the side to move.
///
/// `dests` holds squares from which the enemy king could be attacked:
/// knight moves, slider rays, and pawn-attack squares. `sources` holds
/// moves taken wholesale: own pieces visible from the king along a ray,
/// seventh-rank pawns, the king (castling), and en-passant captures.
///
/// The two rules together are a superset even though `dests` uses current
/// occupancy: a slider move that checks along a ray clear only after
/// moving must itself have stood on that ray, so its source is in
/// `sources` and the move is taken wholesale anyway. No checking move
/// escapes both rules.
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
/// generation at a final mating ply. The superset argument is the whole
/// justification for skipping moves, so this turns it into a property
/// checked across a wide sweep; compiled out in release, so it costs
/// nothing there.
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

    /// FENs paired with a checking move exercising each phenomenon: direct
    /// checks by each piece type, discovered checks (rook, bishop, king),
    /// a knight/queen promotion, castling where the rook checks, and an
    /// en-passant discovery — the last two repeated for Black to move.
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
