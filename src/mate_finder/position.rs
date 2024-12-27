use super::store::Store;
use super::types::ChessMoves;
use super::{constants::*, queue::Queue};
use chess::{Board, BoardStatus, ChessMove, MoveGen};
use std::mem;
use std::str::FromStr;

pub struct Position {
    pub max_depth: u16,
    pub board: Board,
    store: Store,
    queue: Queue,
}

impl Position {
    /// Create a position giving a position as a FEN and max depth.
    pub fn new(fen: String, max_depth: u16) -> Self {
        match Board::from_str(&fen) {
            Ok(board) => Self {
                max_depth,
                board,
                store: Store::new(),
                queue: Queue::new(),
            },
            Err(_) => panic!("FEN not valid"),
        }
    }

    fn find_moves(&self, mut hash: u64) -> Vec<ChessMove> {
        let mut moves = Vec::new();
        let mut mv: Option<ChessMove>;
        let mut old_hash: u64;
        loop {
            (mv, old_hash) = self.store.retreive(hash).unwrap();
            match mv {
                Some(m) => {
                    moves.push(m);
                    hash = old_hash;
                }
                None => {
                    moves.reverse();
                    return moves;
                }
            }
        }
    }

    pub fn analyse(&mut self) -> ChessMoves {
        self.store.insert(self.board.get_hash(), (None, 0));
        self.queue.add(self.board);

        let mut board_old: Board;
        let mut hash_old: u64;
        let mut board_new = mem::MaybeUninit::<Board>::uninit();
        let mut hash_new: u64;
        while self.queue.is_populated() {
            board_old = self.queue.remove().unwrap();
            hash_old = board_old.get_hash();
            if board_old.status() == BoardStatus::Checkmate {
                return ChessMoves(Some(self.find_moves(hash_old)));
            }
            let moves = MoveGen::new_legal(&board_old);
            for mv in moves {
                board_old.make_move(mv, unsafe { &mut *board_new.as_mut_ptr() });
                hash_new = *unsafe { &board_new.as_ptr().as_ref().unwrap().get_hash() };
                if !self.store.contains(hash_new) {
                    self.store.insert(hash_new, (Some(mv), hash_old));
                    self.queue.add(unsafe { *board_new.as_mut_ptr() });
                }
            }
        }
        ChessMoves(None)
    }
}

impl Default for Position {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
            board: Board::default(),
            store: Store::default(),
            queue: Queue::default(),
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
        let mut position = Position::new(fen.to_string(), 2);
        let mate_moves = position.analyse();
        assert_eq!(mate_moves.to_string(), "d6f7");

        let fen = "8/8/8/8/1b6/1k6/8/KB6 b - - 0 1";
        let mut position = Position::new(fen.to_string(), 2);
        let mate_moves = position.analyse();
        assert_eq!(mate_moves.to_string(), "b4c3");

        let fen = "8/4k3/7R/R7/8/8/8/K7 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 2);
        let mate_moves = position.analyse();
        assert_eq!(mate_moves.to_string(), "a5a7, e7d8, h6h8"); // TODO Fix to consider any king move

        let fen = "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1";
        let mut position = Position::new(fen.to_string(), 2);
        let mate_moves = position.analyse();
        assert_eq!(mate_moves.to_string(), "h6h7, h8h7, a5h5");
    }
}
