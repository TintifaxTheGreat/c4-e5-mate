use chess::ChessMove;
use hashbrown::HashMap;

#[derive(Default)]
pub struct Store {
    h: HashMap<u64, (Option<ChessMove>, u64)>,
}

impl Store {
    /// Constructor
    pub fn new() -> Self {
        Self { h: HashMap::new() }
    }

    pub fn contains(&self, key: u64) -> bool {
        self.h.contains_key(&key)
    }

    pub fn insert(&mut self, key: u64, value: (Option<ChessMove>, u64)) {
        self.h.insert(key, value);
    }

    pub fn retreive(&self, key: u64) -> Option<(Option<ChessMove>, u64)> {
        self.h.get(&key).cloned()
    }
}
