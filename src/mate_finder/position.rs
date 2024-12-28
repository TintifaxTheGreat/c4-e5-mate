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
            },
            Err(_) => panic!("FEN not valid"),
        }
    }

    fn find_moves(&mut self, mut hash: u64) {
        let mut moves = Vec::new();
        let mut entry: Entry;

        loop {
            entry = self.store.retreive(hash).unwrap();
            match entry.omv {
                Some(m) => {
                    moves.push(m);
                    hash = entry.previous_hash;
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

        let mut old_board: Board;
        let mut old_hash: u64;
        let mut old_ply: usize;
        let mut board = mem::MaybeUninit::<Board>::uninit();
        let mut hash: u64;

        while self.queue.is_populated() {
            (old_board, old_ply) = self.queue.remove().unwrap();
            old_hash = old_board.get_hash();

            if (old_ply % 2) == 1 && old_board.status() == BoardStatus::Checkmate {
                self.find_moves(old_hash);
            }

            let moves = MoveGen::new_legal(&old_board);
            self.store.update_child_count(old_hash, moves.len());
            for mv in moves {
                old_board.make_move(mv, unsafe { &mut *board.as_mut_ptr() });
                hash = *unsafe { &board.as_ptr().as_ref().unwrap().get_hash() };
                if !self.store.contains(hash) {
                    self.store.insert(
                        hash,
                        Entry {
                            omv: Some(mv),
                            previous_hash: old_hash,
                            child_count: 0,
                        },
                    );
                    if old_ply < self.max_ply {
                        self.queue.add(unsafe { *board.as_mut_ptr() }, old_ply + 1);
                    }
                }
            }
        }
    }

    pub fn get_solutions(&self) -> Solutions {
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
        }
    }
}

// add some tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_position_analyse() {
        let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 1);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(mate_moves.to_string(), "d6f7");

        let fen = "8/8/8/8/1b6/1k6/8/KB6 b - - 0 1";
        let mut position = Position::new(fen.to_string(), 1);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(mate_moves.to_string(), "b4c3");

        let fen = "8/4k3/7R/R7/8/8/8/K7 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 3);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(mate_moves.to_string(), "a5a7, e7d8, h6h8"); // TODO Fix to consider any king move

        let fen = "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 3);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(mate_moves.to_string(), "h6h7, h8h7, a5h5");
    }
}
