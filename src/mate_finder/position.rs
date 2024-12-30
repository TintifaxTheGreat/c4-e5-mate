use super::store::{Entry, Store};
use super::types::{Solution, Solutions};
use super::{constants::*, queue::Queue};
use chess::{Board, BoardStatus, MoveGen};
use std::mem;
use std::str::FromStr;

pub struct Position {
    pub max_ply: usize,
    pub board: Board,
    store: Store,
    queue: Queue,
    solutions: Solutions,
    partials: Vec<u64>,
}

impl Position {
    /// Create a position giving a position as a FEN and max depth.
    pub fn new(fen: String, max_ply: usize) -> Self {
        match Board::from_str(&fen) {
            Ok(board) => Self {
                max_ply,
                board,
                store: Store::new(),
                queue: Queue::new(),
                solutions: Solutions(Vec::new()),
                partials: Vec::new(),
            },
            Err(_) => panic!("FEN not valid"),
        }
    }

    fn nmax(&mut self, previous_board: Board, depth: usize, own_play: bool) -> bool {
        let mut result = false;
        let previous_hash = previous_board.get_hash();

        if depth == 0 {
            if previous_board.status() == BoardStatus::Checkmate {
                self.find_moves(previous_hash);
            }
            return true;
        }
        let mut next_board = mem::MaybeUninit::<Board>::uninit();
        let moves = MoveGen::new_legal(&previous_board);
        self.store.update_child_count(previous_hash, moves.len());
        moves.for_each(|mv| {
            previous_board.make_move(mv, unsafe { &mut *next_board.as_mut_ptr() });
            let new_hash = unsafe { next_board.assume_init_ref().get_hash() };
            if !self.store.contains(new_hash) {
                self.store.insert(
                    new_hash,
                    Entry {
                        omv: Some(mv),
                        previous_hash,
                        child_count: 0,
                    },
                );
                result = self.nmax(unsafe { *next_board.as_ptr() }, depth - 1, !own_play);
            }
        });
        result
    }

    pub fn analyse_2(&mut self) {
        self.store.insert(
            self.board.get_hash(),
            Entry {
                omv: None,
                previous_hash: 0,
                child_count: 0,
            },
        );
        let is_mate: bool = self.nmax(self.board, self.max_ply, true);
    }

    fn find_partials(&mut self) {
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

    pub fn analyse(&mut self) {
        self.store.insert(
            self.board.get_hash(),
            Entry {
                omv: None,
                previous_hash: 0,
                child_count: 0,
            },
        );
        self.queue.add(self.board, 0);

        let mut board: Board;
        let mut hash: u64;
        let mut ply: usize;
        let mut next_board = mem::MaybeUninit::<Board>::uninit();
        let mut next_hash: u64;

        while self.queue.is_populated() {
            (board, ply) = self.queue.remove().unwrap();
            hash = board.get_hash();

            if ply == self.max_ply {
                if board.status() == BoardStatus::Checkmate {
                    self.find_moves(hash);
                }
                continue;
            }

            if ply > self.max_ply {
                panic!("Max ply exceeded");
            }

            let moves = MoveGen::new_legal(&board);
            self.store.update_child_count(hash, moves.len());
            for mv in moves {
                board.make_move(mv, unsafe { &mut *next_board.as_mut_ptr() });
                next_hash = unsafe { next_board.assume_init_ref().get_hash() };
                if !self.store.contains(next_hash) {
                    self.store.insert(
                        next_hash,
                        Entry {
                            omv: Some(mv),
                            previous_hash: hash,
                            child_count: 0,
                        },
                    );
                    self.queue.add(unsafe { *next_board.as_mut_ptr() }, ply + 1);
                }
            }
        }
    }

    pub fn get_solutions(&mut self) -> Solutions {
        self.find_partials(); // TODO need this
        self.solutions.clone()
    }
}

impl Default for Position {
    fn default() -> Self {
        Self {
            max_ply: DEFAULT_MAX_PLY,
            board: Board::default(),
            store: Store::default(),
            queue: Queue::default(),
            solutions: Solutions(Vec::default()),
            partials: Vec::default(),
        }
    }
}
