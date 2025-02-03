use super::constants::*;
use super::store::{Entry, Store};
use super::types::{ChessLines, ChessMoves};
use chess::{Board, BoardStatus, ChessMove, MoveGen};
use core::panic;
use std::collections::HashSet;
use std::mem;
use std::str::FromStr;

pub struct Position {
    pub max_ply: usize,
    pub board: Board,
    store: Store,
    solutions: ChessLines,
    partials: Vec<u64>,
    mate_positions: Vec<u64>,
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
                partials: Vec::new(),
                mate_positions: Vec::new(),
            },
            Err(_) => panic!("FEN not valid"),
        }
    }

    pub fn analyse(&mut self) {
        self.store.insert(
            self.board.get_hash(),
            Entry {
                omv: None,
                child_count: 0,
                depth: self.max_ply + 1,
            },
        );
        self.nmax_alpha(self.board, self.max_ply);
    }

    fn nmax_alpha(&mut self, previous_board: Board, depth: usize) {
        let previous_hash = previous_board.get_hash();

        let mut next_board = mem::MaybeUninit::<Board>::uninit();
        let moves = MoveGen::new_legal(&previous_board); // TODO filter in last level on checks, only
        self.store.update_child_count(previous_hash, moves.len());
        moves.for_each(|mv| {
            previous_board.make_move(mv, unsafe { &mut *next_board.as_mut_ptr() });
            let new_hash = unsafe { next_board.assume_init_ref().get_hash() };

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
                self.nmax_beta(unsafe { *next_board.as_ptr() }, depth - 1);
            }
        });
    }

    fn nmax_beta(&mut self, previous_board: Board, depth: usize) {
        let previous_hash = previous_board.get_hash();

        if previous_board.status() == BoardStatus::Checkmate {
            self.mate_positions.push(previous_hash);
            return;
        }

        if depth == 0 {
            return;
        }
        let mut next_board = mem::MaybeUninit::<Board>::uninit();
        let moves = MoveGen::new_legal(&previous_board); // TODO filter in last level on checks, only
        self.store.update_child_count(previous_hash, moves.len());
        moves.for_each(|mv| {
            previous_board.make_move(mv, unsafe { &mut *next_board.as_mut_ptr() });
            let new_hash = unsafe { next_board.assume_init_ref().get_hash() };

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
                self.nmax_alpha(unsafe { *next_board.as_ptr() }, depth - 1);
            }
        });
    }

    fn collect_mate_positions(&mut self) {
        let mate_positions: Vec<u64> = self.mate_positions.clone();
        mate_positions.iter().for_each(|h| {
            self.find_moves(*h);
        });
    }

    fn collect_partials(&mut self) {
        let partials: Vec<u64> = self.partials.clone();
        for h in partials.iter() {
            self.collect_partials_detail(Vec::new(), *h, false);
        }
    }

    fn collect_partials_detail(&mut self, mm: Vec<ChessMove>, h: u64, opponents_turn: bool) {
        let entry = self.store.retreive(h).unwrap().clone();
        let mut moves: Vec<ChessMove>;
        match &entry.omv {
            Some(omv) => {
                for (mv, hash) in omv {
                    moves = mm.clone();
                    moves.push(*mv);
                    if self.store.is_child_count_greater_than_zero(*hash) && opponents_turn {
                        continue;
                    }
                    self.collect_partials_detail(moves, *hash, !opponents_turn);
                    continue;
                }
            }
            None => {
                moves = mm.clone();
                moves.reverse();
                self.solutions.0.push(ChessMoves(Some(moves)));
            }
        }
    }

    fn find_moves_detail(&mut self, mm: Vec<ChessMove>, top_h: u64, h: u64, opponents_turn: bool) {
        let entry = self.store.retreive(h).unwrap().clone();
        let mut moves: Vec<ChessMove>;
        match entry.omv {
            Some(omv) => {
                for (mv, hash) in omv {
                    moves = mm.clone();
                    moves.push(mv);

                    // TODO optimise all of this
                    if opponents_turn {
                        self.store.decrement_child_count(hash);
                        if self.store.is_child_count_greater_than_zero(hash) {
                            self.partials.push(top_h);
                            continue;
                        }
                    } else {
                        if !self.store.is_child_count_greater_than_zero(hash) {
                            self.partials.push(top_h);
                            continue;
                        }
                        self.store.set_child_count_zero(hash);
                    }
                    self.find_moves_detail(moves, top_h, hash, !opponents_turn);
                }
            }
            None => {
                moves = mm.clone();
                moves.reverse();
                self.solutions.0.push(ChessMoves(Some(moves.to_vec())));
            }
        }
    }

    fn find_moves(&mut self, h: u64) {
        self.find_moves_detail(Vec::new(), h, h, false);
    }

    pub fn get_solutions(&mut self) -> ChessLines {
        self.collect_mate_positions();
        self.collect_partials();

        // TODO amend this mess
        let unique_solutions: HashSet<_> = self.solutions.0.drain(..).collect();
        self.solutions.0 = unique_solutions.into_iter().collect();
        self.solutions.clone()
    }
}

impl Default for Position {
    fn default() -> Self {
        Self {
            max_ply: DEFAULT_MAX_PLY,
            board: Board::default(),
            store: Store::default(),
            solutions: ChessLines(Vec::default()),
            partials: Vec::default(),
            mate_positions: Vec::default(),
        }
    }
}
