use super::checks::check_masks;
use super::memo::Memo;
use super::position::{Position, UNTRACKED_PLY};
use super::types::{ChessLines, ChessMoves};
use cozy_chess::{Board, GameStatus, Move};

impl Position {
    /// Returns the forced-mate distance in plies, or `None` if there is no
    /// forced mate within `max_ply`, using the supplied memo.
    pub(crate) fn distance_with(&self, cache: &mut Memo) -> Option<usize> {
        self.search_distance(cache)
    }

    /// Returns true if `moves` is an optimal forced-mate line from this
    /// position.
    ///
    /// The line is walked from the root, maintaining a memo across the walk.
    /// At each mating-side move (even index, since the root side to move is
    /// the mating side) the move is optimal only if the child's distance is
    /// exactly one less than the current node's distance. At each defender
    /// move (odd index) the defender may play anything legal, so only the
    /// child having *some* distance is required. Every move must be legal in
    /// its position, and the line must end in checkmate with the final
    /// position's distance being 0.
    ///
    /// In forced mode a mating-side move must additionally be a check; a line
    /// whose mating side plays a quiet move is rejected even if it is a
    /// fastest mate in the ordinary sense. The search and the solution walkers
    /// apply the same rule, so verification and enumeration agree.
    pub fn verify_line(&self, moves: &[Move]) -> bool {
        let mut cache = self.memo_for();
        self.verify_line_with(moves, &mut cache)
    }

    /// Returns true if `moves` is an optimal forced-mate line from this
    /// position, using the supplied memo.
    ///
    /// A line longer than the search horizon cannot be an optimal mate line, so
    /// it is rejected up front.
    fn verify_line_with(&self, moves: &[Move], cache: &mut Memo) -> bool {
        if moves.len() > self.max_ply {
            return false;
        }
        let Some(root_distance) = self.search_distance(cache) else {
            return false;
        };
        let mut board = self.board.clone();
        let mut remaining = self.max_ply;
        let mut distance = root_distance;
        for (i, mv) in moves.iter().enumerate() {
            if !board.is_legal(*mv) {
                return false;
            }
            let is_alpha = i % 2 == 0;
            board.play_unchecked(*mv);
            remaining -= 1;
            if is_alpha && self.forced && board.checkers().is_empty() {
                return false;
            }
            let child_distance = self
                .eval_node(&board, !is_alpha, remaining, cache, UNTRACKED_PLY)
                .or_else(|| (is_alpha && board.status() == GameStatus::Won).then_some(0));
            let Some(child_distance) = child_distance else {
                return false;
            };
            if is_alpha && child_distance != distance - 1 {
                return false;
            }
            distance = child_distance;
        }
        board.status() == GameStatus::Won && distance == 0
    }

    /// Returns the forced-mate distance and whether `moves` is an optimal
    /// line, sharing a single memo between the two.
    pub fn check_line(&self, moves: &[Move]) -> (Option<usize>, bool) {
        let mut cache = self.memo_for();
        let distance = self.distance_with(&mut cache);
        let ok = self.verify_line_with(moves, &mut cache);
        (distance, ok)
    }

    /// Streams every forced-mate line available to the side to move within
    /// `max_ply`, calling `f` once per line as it is found.
    ///
    /// Memory is `O(max_ply)` rather than `O(number of lines)`, which matters
    /// because the number of lines is exponential in the count of defender
    /// moves: every legal defence is its own line, so a mate in 12 already
    /// yields over two million. Deep mates cannot be held in memory at all,
    /// but they can be streamed.
    ///
    /// The slice passed to `f` is the line from the current position to mate,
    /// and is only valid for the duration of the call. Clone it to keep it.
    /// Lines are emitted in search order and are distinct by construction,
    /// since each is a different sequence of moves.
    ///
    /// `f` is never called if there is no forced mate within `max_ply`.
    pub fn for_each_solution(&self, mut f: impl FnMut(&[Move])) {
        let mut cache = self.memo_for();
        let Some(target_depth) = self.search_distance(&mut cache) else {
            return;
        };
        let mut path = Vec::new();
        self.collect_solutions(
            &self.board,
            &mut path,
            &mut f,
            true,
            target_depth,
            &mut cache,
        );
    }

    /// Find every forced-mate line available to the side to move within
    /// `max_ply`.
    ///
    /// Returns all lines that force mate within the horizon. An empty
    /// `ChessLines` means no forced mate was found within that horizon.
    ///
    /// This holds every line in memory at once, so it is only suitable for
    /// shallow mates. Use [`Position::for_each_solution`] for anything deep;
    /// a mate in 12 produces over two million lines and a mate in 14 is beyond
    /// what any machine can store.
    pub fn get_solutions(&self) -> ChessLines {
        let mut lines = Vec::new();
        self.for_each_solution(|moves| lines.push(ChessMoves(Some(moves.to_vec()))));
        ChessLines(lines)
    }

    /// Walk every line that the mating side can force, using the values
    /// `eval_node` memoised, and collect them.
    ///
    /// `to_mate` is the current node's distance to mate. The mating side may
    /// only play a move that keeps that distance falling, so the line stays a
    /// fastest mate. The defender may play anything legal, and a defence that
    /// walks into a quicker mate yields a correspondingly shorter line.
    ///
    /// Only a mated defender terminates a solution line; a mated mating side
    /// does not. The search horizon at each node is what keys the memo, and it
    /// is distinct from `to_mate`, the distance to mate. Because `eval_node`
    /// returns on a mate without memoising it, the lookup falls back to reading
    /// the board; the child is a defender node exactly when the current node
    /// belongs to the mating side.
    ///
    /// `eval_node`'s alpha narrowing skips children that cannot improve the
    /// minimum, so their exact distance may be absent from the memo; on a miss
    /// this re-evaluates to recover it. The result is horizon-independent and
    /// bounded by the remaining depth.
    ///
    /// The mating side must pick a fastest mate. The defender is free, but a
    /// defender node of distance `to_mate` has every child at `<= to_mate - 1`
    /// by construction, so a larger value cannot belong to the line. With a
    /// hash-only memo the lookup is horizon-independent, so this bound must be
    /// explicit.
    fn collect_solutions<F: FnMut(&[Move])>(
        &self,
        board: &Board,
        path: &mut Vec<Move>,
        emit: &mut F,
        is_alpha: bool,
        to_mate: usize,
        cache: &mut Memo,
    ) {
        if board.status() == GameStatus::Won {
            if !is_alpha {
                emit(path);
            }
            return;
        }

        let mut walk = |moves: cozy_chess::PieceMoves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);
                if is_alpha && self.forced && child.checkers().is_empty() {
                    continue;
                }

                let child_value = cache
                    .get(child.hash())
                    .and_then(|entry| entry.exact)
                    .map(|exact| exact as usize)
                    .or_else(|| {
                        self.eval_node(&child, !is_alpha, to_mate - 1, cache, UNTRACKED_PLY)
                    });

                let Some(child_value) = child_value else {
                    continue;
                };

                if is_alpha {
                    if child_value != to_mate - 1 {
                        continue;
                    }
                } else if child_value > to_mate - 1 {
                    continue;
                }

                path.push(mv);
                self.collect_solutions(&child, path, emit, !is_alpha, child_value, cache);
                path.pop();
            }
        };

        if is_alpha && self.forced {
            let masks = check_masks(board);
            board.generate_moves_for(masks.sources, |moves| {
                walk(moves);
                false
            });
            board.generate_moves_for(!masks.sources, |mut moves| {
                moves.to &= masks.dests;
                walk(moves);
                false
            });
        } else {
            board.generate_moves(|moves| {
                walk(moves);
                false
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::mate_finder::position::Position;
    use cozy_chess::Move;
    use std::str::FromStr;

    /// A mate-in-2: `a5a7` forks the queen and king, the queen takes the
    /// rook, and `h6h8` mates.
    const MATE_IN_2_FEN: &str = "8/4k3/7R/R7/8/8/8/K7 w - - 0 1";

    fn parse_pv(tokens: &str) -> Vec<Move> {
        tokens
            .split_whitespace()
            .map(|t| Move::from_str(t).unwrap())
            .collect()
    }

    #[test]
    fn verify_line_accepts_correct_line() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(p.verify_line(&parse_pv("a5a7 e7d8 h6h8")));
    }

    /// `a5b5` also forks, but the king escapes to `e8`, so the line is not a
    /// fastest mate: the mating side's first move must be `a5a7`.
    #[test]
    fn verify_line_rejects_non_fastest_mating_side_move() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(!p.verify_line(&parse_pv("a5b5 e7e8 h6h8")));
    }

    #[test]
    fn verify_line_rejects_illegal_move() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(!p.verify_line(&parse_pv("a5a5 e7d8 h6h8")));
    }

    /// A five-move line is longer than the three-ply horizon. Every move is
    /// legal, so only the length guard rejects it.
    #[test]
    fn verify_line_rejects_over_long_line() {
        let fen = "1r4k1/8/5PP1/K7/6NR/7B/1r6/7R w - - 0 1";
        let pv = crate::mate_finder::epd::resolve_pv(
            fen,
            &["g4h6", "g8h8", "h6f7", "h8g8", "h4h8"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
        )
        .expect("PV resolves to legal moves");
        assert_eq!(pv.len(), 5);
        let p = Position::new(fen.to_string(), 3);
        assert!(!p.verify_line(&pv));
    }
}
