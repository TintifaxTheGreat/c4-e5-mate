//! The transposition table shared by the forced-mate search.

use hashbrown::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// What is known about one position's forced-mate distance.
///
/// Two kinds of knowledge are recorded, because they have different scope. An
/// `exact` distance is a property of the position and stays valid at any
/// horizon: a shorter mate needs *less* horizon, so it can never be missed by
/// searching deeper, and extra horizon only adds longer alternatives that
/// cannot beat the minimum. A failure, by contrast, proves only "no mate within
/// `failed_depth` plies", so it may be reused for a query at or below that
/// depth and not above it.
///
/// Recording failures as well as exact values is what keeps the search from
/// re-exploring the same subtrees. Without it a node that fails is re-searched
/// every time it is reached, and again in every iterative-deepening iteration,
/// which makes sparse endgames intractable.
#[derive(Clone, Copy, Default)]
pub(crate) struct Entry {
    pub(crate) exact: Option<u16>,
    pub(crate) failed_depth: u16,
}

/// A `Hasher` that returns the 64-bit key unchanged.
///
/// Valid only because the memo key is a Zobrist hash, which is uniformly
/// distributed across all 64 bits. `hashbrown` takes the high 7 bits as a
/// control tag and the low bits as the bucket index, so the key must be
/// uniform in both — true of a Zobrist hash, but not of structured keys such
/// as sequential integers. A pass-through hasher over such keys would cluster
/// catastrophically; keep this type private to the memo so it cannot become a
/// general-purpose utility.
#[derive(Default)]
pub(crate) struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 << 8) | b as u64;
        }
    }

    fn write_u64(&mut self, int: u64) {
        self.0 = int;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

pub(crate) type Memo = HashMap<u64, Entry, BuildHasherDefault<IdentityHasher>>;
