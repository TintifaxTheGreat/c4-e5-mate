use super::constants::*;
use super::store::{Entry, Store};
use super::types::{ChessLines, ChessMoves};
use cozy_chess::{Board, GameStatus, Move};
use hashbrown::HashMap;
use std::collections::HashSet;
use std::str::FromStr;

pub struct Position {
    pub max_ply: usize,
    pub board: Board,
    store: Store,
    solutions: ChessLines,
}

impl Position {
    /// Create a position giving a position as a FEN and max depth.
    pub fn new(fen: String, max_ply: usize) -> Self {
        assert!(max_ply % 2 == 1, "Max ply must be odd");
        match Board::from_str(&fen) {
            Ok(board) => Self {
                max_ply,
                board,
                store: Store::new(),
                solutions: ChessLines(Vec::new()),
            },
            Err(_) => panic!("FEN not valid"),
        }
    }

    pub fn analyse(&mut self) {
        self.store.insert(
            self.board.hash(),
            Entry {
                omv: None,
                child_count: 0,
                depth: self.max_ply + 1,
            },
        );
        self.nmax_alpha(self.board.clone(), self.max_ply);
    }

    fn nmax_alpha(&mut self, previous_board: Board, depth: usize) {
        let previous_hash = previous_board.hash();

        let mut count = 0;
        previous_board.generate_moves(|moves| {
            // TODO filter in last level on checks, only

            for mv in moves {
                count += 1;
                let mut new_board = previous_board.clone();
                new_board.play_unchecked(mv);
                let new_hash = new_board.hash();
                if !self
                    .store
                    .contains_higher_or_equal_depth(new_hash, depth, mv, previous_hash)
                {
                    self.store.insert(
                        new_hash,
                        Entry {
                            omv: Some(vec![(mv, previous_hash)]),
                            child_count: 0,
                            depth,
                        },
                    );
                    self.nmax_beta(new_board, depth - 1);
                }
            }
            false
        });
        self.store.update_child_count(previous_hash, count);
    }

    fn nmax_beta(&mut self, previous_board: Board, depth: usize) {
        let previous_hash = previous_board.hash();

        let mut count = 0;
        if previous_board.status() == GameStatus::Won {
            return;
        }

        if depth == 0 {
            return;
        }

        previous_board.generate_moves(|moves| {
            for mv in moves {
                count += 1;
                let mut new_board = previous_board.clone();
                new_board.play_unchecked(mv);
                let new_hash = new_board.hash();
                if !self
                    .store
                    .contains_higher_or_equal_depth(new_hash, depth, mv, previous_hash)
                {
                    self.store.insert(
                        new_hash,
                        Entry {
                            omv: Some(vec![(mv, previous_hash)]),
                            child_count: 0,
                            depth,
                        },
                    );
                    self.nmax_alpha(new_board, depth - 1);
                }
            }
            false
        });
        self.store.update_child_count(previous_hash, count);
    }

    /// Evaluate a position to get its forced-mate distance in plies.
    ///
    /// `remaining` is the number of plies still available, mirroring the depth
    /// `analyse` searched with, so the memo is keyed on (hash, remaining): the
    /// same position has different values depending on how much horizon is left.
    /// Alpha (mating side): min over children + 1, if any child forces mate.
    /// Beta (defender): max over children + 1, only if ALL children force mate.
    fn eval_node(
        &self,
        board: &Board,
        is_alpha: bool,
        remaining: usize,
        cache: &mut HashMap<(u64, usize), Option<usize>>,
    ) -> Option<usize> {
        match board.status() {
            // The side to move is checkmated.
            GameStatus::Won => return Some(0),
            // Stalemate or another draw: the defender is not mated.
            GameStatus::Drawn => return None,
            GameStatus::Ongoing => {}
        }

        if remaining == 0 {
            return None;
        }

        let key = (board.hash(), remaining);
        if let Some(v) = cache.get(&key) {
            return *v;
        }

        let result: Option<usize> = if is_alpha {
            let mut min_d = usize::MAX;
            board.generate_moves(|moves| {
                for mv in moves {
                    let mut child = board.clone();
                    child.play_unchecked(mv);
                    // Only explore positions visited during analysis.
                    if !self.store.contains(child.hash()) {
                        continue;
                    }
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
                    if !self.store.contains(child.hash()) {
                        all_win = false;
                        break;
                    }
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

        cache.insert(key, result);
        result
    }

    pub fn get_solutions(&mut self) -> ChessLines {
        let mut cache = HashMap::<(u64, usize), Option<usize>>::new();
        let target_depth = match self.eval_node(&self.board, true, self.max_ply, &mut cache) {
            Some(d) => d,
            None => return self.solutions.clone(),
        };

        let mut solutions: Vec<Vec<Move>> = Vec::new();
        let mut path = Vec::new();
        self.collect_solutions(&self.board, &mut path, &mut solutions, target_depth, &cache);

        let unique_solutions: HashSet<_> =
            solutions.into_iter().map(|m| ChessMoves(Some(m))).collect();
        self.solutions.0 = unique_solutions.into_iter().collect();

        self.solutions.clone()
    }

    /// Walk the lines that mate in exactly `target_depth` plies, using the
    /// values `eval_node` memoised, and collect them.
    fn collect_solutions(
        &self,
        board: &Board,
        path: &mut Vec<Move>,
        solutions: &mut Vec<Vec<Move>>,
        target_depth: usize,
        cache: &HashMap<(u64, usize), Option<usize>>,
    ) {
        if board.status() == GameStatus::Won {
            if path.len() == target_depth {
                solutions.push(path.clone());
            }
            return;
        }

        if path.len() >= target_depth {
            return;
        }

        // Plies left before mate, and plies left in the analysed tree: the
        // latter is the memo key, the former the value a move must match.
        let to_mate = target_depth - path.len();
        let in_tree = self.max_ply - path.len();

        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);
                if !self.store.contains(child.hash()) {
                    continue;
                }

                let child_value = cache
                    .get(&(child.hash(), in_tree - 1))
                    .copied()
                    .flatten()
                    .or_else(|| (child.status() == GameStatus::Won).then_some(0));

                // Both sides follow only moves that keep the line at the target
                // length: the mating side has to pick the fastest mate, and a
                // defence that allows a quicker one belongs to a shorter line.
                if child_value == Some(to_mate - 1) {
                    path.push(mv);
                    self.collect_solutions(&child, path, solutions, target_depth, cache);
                    path.pop();
                }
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
            store: Store::default(),
            solutions: ChessLines(Vec::default()),
        }
    }
}
