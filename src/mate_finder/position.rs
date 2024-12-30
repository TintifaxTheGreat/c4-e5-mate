use super::constants::*;
use super::store::{Entry, Store};
use super::types::{Solution, Solutions};
use chess::{Board, BoardStatus, MoveGen};
use std::mem;
use std::str::FromStr;

pub struct Position {
    pub max_ply: usize,
    pub board: Board,
    store: Store,
    solutions: Solutions,
    partials: Vec<u64>,
    mate_positions: Vec<u64>,
}

impl Position {
    /// Create a position giving a position as a FEN and max depth.
    pub fn new(fen: String, max_ply: usize) -> Self {
        match Board::from_str(&fen) {
            Ok(board) => Self {
                max_ply,
                board,
                store: Store::new(),
                solutions: Solutions(Vec::new()),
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
                previous_hash: 0,
                child_count: 0,
                depth: self.max_ply + 1,
            },
        );
        self.nmax(self.board, self.max_ply);
    }

    fn nmax(&mut self, previous_board: Board, depth: usize) {
        let previous_hash = previous_board.get_hash();

        if depth == 0 {
            if previous_board.status() == BoardStatus::Checkmate {
                self.mate_positions.push(previous_hash);
            }
            return;
        }
        let mut next_board = mem::MaybeUninit::<Board>::uninit();
        let moves = MoveGen::new_legal(&previous_board);
        self.store.update_child_count(previous_hash, moves.len());
        moves.for_each(|mv| {
            previous_board.make_move(mv, unsafe { &mut *next_board.as_mut_ptr() });
            let new_hash = unsafe { next_board.assume_init_ref().get_hash() };
            if !self.store.update_if_lower_depth(new_hash, depth) {
                self.store.insert(
                    new_hash,
                    Entry {
                        omv: Some(mv),
                        previous_hash,
                        child_count: 0,
                        depth,
                    },
                );
                self.nmax(unsafe { *next_board.as_ptr() }, depth - 1);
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
        let mut entry: Entry;
        let mut hash: u64;
        for h in self.partials.iter() {
            let mut moves = Vec::new();
            hash = *h;
            let mut opponents_turn = true;
            loop {
                opponents_turn = !opponents_turn;
                entry = self.store.retreive(hash).unwrap();
                match entry.omv {
                    Some(m) => {
                        moves.push(m);
                        hash = entry.previous_hash;
                        if self.store.is_child_count_greater_than_zero(hash) && opponents_turn {
                            break;
                        }
                    }
                    None => {
                        moves.reverse();
                        self.solutions.0.push(Solution(Some(moves)));
                        break;
                    }
                }
            }
        }
    }

    fn find_moves(&mut self, h: u64) {
        let mut moves = Vec::new();
        let mut entry: Entry;
        let mut opponents_turn = true;
        let mut hash = h; //TODO optimise this
        loop {
            opponents_turn = !opponents_turn;
            entry = self.store.retreive(hash).unwrap();
            match entry.omv {
                Some(m) => {
                    moves.push(m);
                    hash = entry.previous_hash;

                    // TODO optimise all of this
                    if opponents_turn {
                        self.store.decrement_child_count(hash);
                        if self.store.is_child_count_greater_than_zero(hash) {
                            self.partials.push(h);
                            return;
                        }
                    } else {
                        if !self.store.is_child_count_greater_than_zero(hash) {
                            self.partials.push(h);
                            return;
                        }
                        self.store.set_child_count_zero(hash);
                    }
                }
                None => {
                    moves.reverse();
                    self.solutions.0.push(Solution(Some(moves)));
                    return;
                }
            }
        }
    }

    pub fn get_solutions(&mut self) -> Solutions {
        self.collect_mate_positions();
        self.collect_partials();
        self.solutions.clone()
    }
}

impl Default for Position {
    fn default() -> Self {
        Self {
            max_ply: DEFAULT_MAX_PLY,
            board: Board::default(),
            store: Store::default(),
            solutions: Solutions(Vec::default()),
            partials: Vec::default(),
            mate_positions: Vec::default(),
        }
    }
}
