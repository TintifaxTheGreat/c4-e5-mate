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
                    if opponents_turn {
                        println!("Move / Hash: {:?} / {}", m.to_string(), hash);
                        if self.store.decrement_child_count(hash) {
                            self.partials.push(h);
                            break;
                        }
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
                next_hash = *unsafe { &next_board.as_ptr().as_ref().unwrap().get_hash() };
                if !self.store.contains(next_hash) {
                    // TODO what about permutations?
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
        self.find_partials(); //TODO: We need this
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
        assert_eq!(
            mate_moves.to_string(),
            "a5a7, e7d8, h6h8\na5a7, e7e8, h6h8\na5a7, e7f8, h6h8"
        );

        let fen = "7k/8/6K1/6R1/8/8/8/8 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 3);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(
            mate_moves.to_string(),
            "g5a5, h8g8, a5a8\ng5b5, h8g8, b5b8\ng5c5, h8g8, c5c8\ng5d5, h8g8, d5d8\ng5e5, h8g8, e5e8\ng6f7, h8h7, g5h5"
        );

        let fen = "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 3);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(mate_moves.to_string(), "h6h7, h8h7, a5h5");

        let fen = "rn1r2k1/1pq2p1p/p2p1bpB/3P4/P3Q3/2PB4/5PPP/2R1R1K1 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 3);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(mate_moves.to_string(), "e4e8, d8e8, e1e8");

        /*
        let fen = " 0 1";
        let mut position = Position::new(fen.to_string(), 7);
        position.analyse();
        let mate_moves = position.get_solutions();
        assert_eq!(mate_moves.to_string(), "e4e8, d8e8, e1e8");
        */
    }
}
