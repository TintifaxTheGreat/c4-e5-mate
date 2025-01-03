use chess::ChessMove;
use hashbrown::HashMap;

#[derive(Clone)]
pub struct Entry {
    pub omv: Option<Vec<(ChessMove, u64)>>,
    pub child_count: usize,
    pub depth: usize,
}

#[derive(Default)]
pub struct Store {
    h: HashMap<u64, Entry>,
}

impl Store {
    /// Constructor
    pub fn new() -> Self {
        Self { h: HashMap::new() }
    }

    pub fn contains(&self, key: u64) -> bool {
        self.h.contains_key(&key)
    }

    pub fn contains_higher_or_equal_depth(
        &mut self,
        key: u64,
        depth: usize,
        mv: ChessMove,
        hash: u64,
    ) -> bool {
        match self.h.get_mut(&key) {
            Some(entry) => match entry.depth {
                d if d < depth => false,
                d if d == depth => {
                    entry.omv.as_mut().unwrap().push((mv, hash));
                    true
                }
                _ => true,
            },
            None => false,
        }
    }

    pub fn insert(&mut self, key: u64, value: Entry) {
        self.h.insert(key, value);
    }

    pub fn retreive(&self, key: u64) -> Option<Entry> {
        self.h.get(&key).cloned() // TODO: Check if this is correct
    }

    pub fn update_child_count(&mut self, key: u64, count: usize) {
        if let Some(entry) = self.h.get_mut(&key) {
            entry.child_count = count;
        }
    }

    pub fn decrement_child_count(&mut self, key: u64) {
        //TODO we could do this in one step
        if let Some(entry) = self.h.get_mut(&key) {
            entry.child_count -= 1;
        }
    }

    pub fn is_child_count_greater_than_zero(&self, key: u64) -> bool {
        if let Some(entry) = self.h.get(&key) {
            return entry.child_count > 0;
        }
        false
    }

    pub fn set_child_count_zero(&mut self, key: u64) {
        if let Some(entry) = self.h.get_mut(&key) {
            entry.child_count = 0;
        }
    }

    pub fn get_size(&self) -> usize {
        self.h.len()
    }
}
