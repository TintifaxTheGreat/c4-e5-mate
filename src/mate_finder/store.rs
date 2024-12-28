use chess::ChessMove;
use hashbrown::HashMap;

#[derive(Clone)]
pub struct Entry {
    pub omv: Option<ChessMove>,
    pub previous_hash: u64,
    pub child_count: usize,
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

    // will decrement the count and return true if the child count is > 0
    pub fn decrement_child_count(&mut self, key: u64) -> bool {
        if let Some(entry) = self.h.get_mut(&key) {
            if entry.child_count > 0 {
                // remove this
                entry.child_count -= 1;
            }
            return entry.child_count > 0;
        }
        false
    }

    pub fn is_child_count_greater_than_zero(&self, key: u64) -> bool {
        if let Some(entry) = self.h.get(&key) {
            return entry.child_count > 0;
        }
        false
    }

    pub fn get_size(&self) -> usize {
        self.h.len()
    }
}
