use chess::Board;

struct Node {
    board: Board,
    ply: usize,
    next: Option<Box<Node>>,
}

impl Node {
    fn new(board: Board, ply: usize) -> Self {
        Self {
            board,
            next: None,
            ply,
        }
    }
}

#[derive(Default)]
pub struct Queue {
    head: Option<Box<Node>>,
    tail: Option<*mut Node>,
}

impl Queue {
    pub fn new() -> Self {
        Self {
            head: None,
            tail: None,
        }
    }

    pub fn is_populated(&self) -> bool {
        self.head.is_some()
    }

    pub fn add(&mut self, board: Board, ply: usize) {
        let node = Box::into_raw(Box::new(Node::new(board, ply)));
        unsafe {
            (*node).next = None;
            match self.tail {
                Some(tail) => {
                    (*tail).next = Some(Box::from_raw(node));
                }
                None => {
                    self.head = Some(Box::from_raw(node));
                }
            }
            self.tail = Some(node);
        }
    }

    pub fn remove(&mut self) -> Option<(Board, usize)> {
        self.head.take().map(|mut node| {
            self.head = node.next.take();
            if self.head.is_none() {
                self.tail = None;
            }
            (node.board, node.ply)
        })
    }

    pub fn get_size(&self) -> usize {
        let mut size = 0;
        let mut current = &self.head;
        while let Some(node) = current {
            size += 1;
            current = &node.next;
        }
        size
    }
}
