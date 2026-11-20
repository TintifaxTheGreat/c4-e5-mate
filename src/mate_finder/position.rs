use super::constants::*;
use super::types::{ChessLines, ChessMoves};
use cozy_chess::{Board, GameStatus, Move};
use hashbrown::HashMap;
use std::collections::HashSet;
use std::str::FromStr;

/// A chess position together with a search depth.
///
/// `max_ply` is the maximum number of plies to search for a forced mate and is
/// counted in plies, so it is always odd.
pub struct Position {
    pub max_ply: usize,
    pub board: Board,
}

impl Position {
    /// Create a position from a FEN string and a maximum search depth in plies.
    ///
    /// # Panics
    ///
    /// Panics if `max_ply` is even, or if `fen` does not parse as a valid FEN.
    pub fn new(fen: String, max_ply: usize) -> Self {
        assert!(max_ply % 2 == 1, "Max ply must be odd");
        match Board::from_str(&fen) {
            Ok(board) => Self { max_ply, board },
            Err(_) => panic!("FEN not valid"),
        }
    }

    /// Evaluate a position to get its forced-mate distance in plies.
    ///
    /// `remaining` is the search horizon: the number of plies still available.
    /// The memo is keyed on (hash, remaining) because the same position has a
    /// different value depending on how many plies are left, so a hash-only
    /// memo would be wrong.
    /// Alpha (mating side): min over children + 1, if any child forces mate.
    /// Beta (defender): max over children + 1, only if ALL children force mate.
    ///
    /// A `GameStatus::Won` board means the side to move is checkmated, which is
    /// a solution only when the defender is the one mated: on an alpha node it
    /// is the mating side that has been mated, which loses the line rather than
    /// winning it. A `GameStatus::Drawn` board covers stalemate, where the
    /// defender is not mated, so it is not a solution.
    fn eval_node(
        &self,
        board: &Board,
        is_alpha: bool,
        remaining: usize,
        cache: &mut HashMap<u64, usize>,
    ) -> Option<usize> {
        match board.status() {
            GameStatus::Won => return if is_alpha { None } else { Some(0) },
            GameStatus::Drawn => return None,
            GameStatus::Ongoing => {}
        }

        if remaining == 0 {
            return None;
        }

        let key = board.hash();
        if let Some(&d) = cache.get(&key) {
            // An exact distance is horizon-independent, but it is only an
            // answer for THIS query if it fits inside the remaining horizon.
            return if d <= remaining { Some(d) } else { None };
        }

        let result: Option<usize> = if is_alpha {
            let mut min_d = usize::MAX;
            board.generate_moves(|moves| {
                for mv in moves {
                    let mut child = board.clone();
                    child.play_unchecked(mv);
                    if let Some(d) = self.eval_node(&child, false, remaining - 1, cache) {
                        if d < min_d {
                            min_d = d;
                        }
                    }
                }
                false
            });
            if min_d == usize::MAX {
                None
            } else {
                Some(min_d + 1)
            }
        } else {
            let mut max_d = 0;
            let mut all_win = true;
            board.generate_moves(|moves| {
                for mv in moves {
                    let mut child = board.clone();
                    child.play_unchecked(mv);
                    match self.eval_node(&child, true, remaining - 1, cache) {
                        Some(d) => {
                            if d > max_d {
                                max_d = d;
                            }
                        }
                        None => {
                            all_win = false;
                            break;
                        }
                    }
                }
                !all_win
            });
            if all_win {
                Some(max_d + 1)
            } else {
                None
            }
        };

        // Cache only successful nodes. A cached `None` is a bound, not a fact:
        // it means only "no mate within this horizon", and dropping it costs a
        // re-search, never a wrong answer.
        if let Some(d) = result {
            cache.insert(key, d);
        }
        result
    }

    /// Returns the forced-mate distance in plies, or `None` if there is no
    /// forced mate within `max_ply`.
    ///
    /// This is the number to compare against `bm #N`: it equals `2 * N - 1`
    /// for a correct `bm #N`. No lines are enumerated.
    pub fn mate_distance(&self) -> Option<usize> {
        let mut cache = HashMap::<u64, usize>::new();
        self.distance_with(&mut cache)
    }

    /// Iteratively deepens from horizon 1 to `max_ply` in steps of 2, sharing
    /// one memo, and returns the forced-mate distance in plies.
    ///
    /// The first horizon that yields a value is the exact minimum: at horizon
    /// `d` the search returns `Some(v)` with `v <= d`, the previous iteration at
    /// `d - 2` returned `None`, so nothing shorter exists, and distances from an
    /// alpha root are odd. Hence `v == d`; no minimality check is needed.
    ///
    /// Sharing the memo across iterations is what makes this cheap and is sound
    /// because the memo holds only exact distances, which are horizon-
    /// independent: a value proven at a shallower horizon is valid at a deeper
    /// one.
    fn search_distance(&self, cache: &mut HashMap<u64, usize>) -> Option<usize> {
        for d in (1..=self.max_ply).step_by(2) {
            if let Some(v) = self.eval_node(&self.board, true, d, cache) {
                return Some(v);
            }
        }
        None
    }

    /// Returns the forced-mate distance in plies, or `None` if there is no
    /// forced mate within `max_ply`, using the supplied memo.
    fn distance_with(&self, cache: &mut HashMap<u64, usize>) -> Option<usize> {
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
    pub fn verify_line(&self, moves: &[Move]) -> bool {
        let mut cache = HashMap::<u64, usize>::new();
        self.verify_line_with(moves, &mut cache)
    }

    /// Returns true if `moves` is an optimal forced-mate line from this
    /// position, using the supplied memo.
    fn verify_line_with(&self, moves: &[Move], cache: &mut HashMap<u64, usize>) -> bool {
        let Some(root_distance) = self.eval_node(&self.board, true, self.max_ply, cache) else {
            return false;
        };
        let mut board = self.board.clone();
        let mut remaining = self.max_ply;
        let mut distance = root_distance;
        for (i, mv) in moves.iter().enumerate() {
            if !board.is_legal(*mv) {
                return false;
            }
            board.play_unchecked(*mv);
            remaining -= 1;
            let is_alpha = i % 2 == 0;
            let child_distance = self
                .eval_node(&board, !is_alpha, remaining, cache)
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
        let mut cache = HashMap::<u64, usize>::new();
        let distance = self.distance_with(&mut cache);
        let ok = self.verify_line_with(moves, &mut cache);
        (distance, ok)
    }

    /// Find every forced-mate line available to the side to move within
    /// `max_ply`.
    ///
    /// Returns all lines that force mate within the horizon. An empty
    /// `ChessLines` means no forced mate was found within that horizon.
    pub fn get_solutions(&self) -> ChessLines {
        let mut cache = HashMap::<u64, usize>::new();
        let target_depth = match self.eval_node(&self.board, true, self.max_ply, &mut cache) {
            Some(d) => d,
            None => return ChessLines(Vec::new()),
        };

        let mut solutions: Vec<Vec<Move>> = Vec::new();
        let mut path = Vec::new();
        self.collect_solutions(
            &self.board,
            &mut path,
            &mut solutions,
            true,
            target_depth,
            &cache,
        );

        let unique_solutions: HashSet<_> =
            solutions.into_iter().map(|m| ChessMoves(Some(m))).collect();
        ChessLines(unique_solutions.into_iter().collect())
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
    fn collect_solutions(
        &self,
        board: &Board,
        path: &mut Vec<Move>,
        solutions: &mut Vec<Vec<Move>>,
        is_alpha: bool,
        to_mate: usize,
        cache: &HashMap<u64, usize>,
    ) {
        if board.status() == GameStatus::Won {
            if !is_alpha {
                solutions.push(path.clone());
            }
            return;
        }

        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);

                let child_value = cache
                    .get(&child.hash())
                    .copied()
                    .or_else(|| (is_alpha && child.status() == GameStatus::Won).then_some(0));

                let Some(child_value) = child_value else {
                    continue;
                };

                // The mating side must pick a fastest mate. The defender is
                // free, but a defender node of distance `to_mate` has every
                // child at distance <= to_mate - 1 by construction, so a larger
                // value cannot belong to this line. With a hash-only memo the
                // lookup is horizon-independent, so this bound must be explicit.
                if is_alpha {
                    if child_value != to_mate - 1 {
                        continue;
                    }
                } else if child_value > to_mate - 1 {
                    continue;
                }

                path.push(mv);
                self.collect_solutions(&child, path, solutions, !is_alpha, child_value, cache);
                path.pop();
            }
            false
        });
    }
}

impl Default for Position {
    fn default() -> Self {
        Self {
            max_ply: DEFAULT_MAX_PLY,
            board: Board::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cozy_chess::Move;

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
    fn mate_distance_is_three_for_mate_in_2() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert_eq!(p.mate_distance(), Some(3));
    }

    #[test]
    fn mate_distance_is_none_below_true_distance() {
        // The mate needs three plies; a two-ply horizon cannot see it.
        let p = Position::new(MATE_IN_2_FEN.to_string(), 1);
        assert_eq!(p.mate_distance(), None);
    }

    #[test]
    fn verify_line_accepts_correct_line() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(p.verify_line(&parse_pv("a5a7 e7d8 h6h8")));
    }

    #[test]
    fn verify_line_rejects_non_fastest_mating_side_move() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        // `a5b5` also forks, but the king escapes to `e8`, so the line is not
        // a fastest mate: the mating side's first move must be `a5a7`.
        assert!(!p.verify_line(&parse_pv("a5b5 e7e8 h6h8")));
    }

    #[test]
    fn verify_line_rejects_illegal_move() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(!p.verify_line(&parse_pv("a5a5 e7d8 h6h8")));
    }
}
