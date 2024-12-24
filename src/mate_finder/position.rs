use super::{constants::*, queue::Queue};
use chess::{Board, BoardStatus, ChessMove, MoveGen};
use std::collections::HashSet;
use std::mem;
use std::str::FromStr;

pub struct Position {
    pub max_depth: u16,
    pub board: Board,
    store: HashSet<u64>,
    queue: Queue,
}

impl Position {
    /// Create a position giving a position as a FEN and max depth.
    pub fn new(fen: String, max_depth: u16) -> Self {
        match Board::from_str(&fen) {
            Ok(board) => Self {
                max_depth,
                board,
                store: HashSet::new(),
                queue: Queue::new(),
            },
            Err(_) => panic!("FEN not valid"),
        }
    }

    pub fn analyse(&mut self) -> Option<(ChessMove, u16)> {
        let mut _depth: u16 = 1;
        self.store.insert(self.board.get_hash());
        self.queue.add(self.board);

        let mut current_board: Board;
        let mut bresult = mem::MaybeUninit::<Board>::uninit();
        let mut hash: u64;
        while self.queue.is_populated() {
            current_board = self.queue.remove().unwrap();
            if current_board.status() == BoardStatus::Checkmate {
                //return Some((current_board.  .last_move().unwrap(), depth));
            }
            let moves = MoveGen::new_legal(&current_board);
            for mv in moves {
                current_board.make_move(mv, unsafe { &mut *bresult.as_mut_ptr() });
                hash = *unsafe { &bresult.as_ptr().as_ref().unwrap().get_hash() };
                if !self.store.contains(&hash) {
                    self.store.insert(hash);
                    self.queue.add(unsafe { *bresult.as_mut_ptr() });
                }
                //current_board.unmake_move(mv, unsafe { &mut *bresult.as_mut_ptr() });
            }
        }

        let moves = MoveGen::new_legal(&self.board);
        if let Some(first_move) = moves.into_iter().next() {
            return Some((first_move, 7)); // TODO remove this
        }
        None
    }
}

impl Default for Position {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
            board: Board::default(),
            store: HashSet::default(),
            queue: Queue::default(),
        }
    }
}
