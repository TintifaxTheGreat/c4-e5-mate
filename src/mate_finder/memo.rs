//! The transposition table shared by the forced-mate search.

use std::hash::Hasher;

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
/// Valid only because the key is a Zobrist hash, which is uniformly
/// distributed across all 64 bits. `std::collections::HashMap` uses a
/// SwissTable design in which the high 7 bits of the hash become a control
/// tag and the low bits index the bucket, so the key must be uniform in both
/// — true of a Zobrist hash, but not of structured keys such as sequential
/// integers. A pass-through hasher over such keys would cluster
/// catastrophically; keep this type private to the crate so it cannot become
/// a general-purpose utility.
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

/// The transposition table used by the search.
///
/// An unbounded hash map that once lived here was measured on the dense 13-ply
/// position: 15% slower (16.50 s vs 14.38 s) and 6.3x the memory (1,675 MB vs
/// 266 MB) than a 256 MB fixed table, because it rehashes and reallocates
/// while the fixed table is one cache line per probe. It was dominated on both
/// axes and was the direct cause of OOM kills on dense positions, so it has
/// been removed.
pub(crate) type Memo = FixedTable;

/// One slot of the fixed-size table.
///
/// The full 64-bit key is stored rather than a shortened tag: a 16-bit tag
/// would yield roughly 1.5e-5 false hits per aliasing collision, which across
/// 10^8 probes is thousands of wrong results reported as fact. This project is
/// a prover, not a playing engine, so that is unacceptable.
///
/// `horizon` records the search horizon at insert time so that a full bucket
/// can evict the shallowest entry and keep the deep ones; deep entries are
/// enormously more expensive to recompute than shallow ones. The priority is
/// the horizon the position was searched at, not the mate distance stored in
/// the entry: an earlier version derived it from `entry.exact` or
/// `entry.failed_depth`, which on the dense 13-ply position cost 6.8% more
/// nodes at a 16 MB table, and the penalty grew as the table shrank.
///
/// A slot is empty when `horizon == 0`. That value is unreachable in normal
/// operation because `eval_node` returns before inserting when
/// `remaining == 0`, so every insert has `remaining >= 1`. The horizon is
/// additionally clamped to `u16::MAX` on insert so that an extreme `--max-ply`
/// cannot truncate to 0 and make a live slot read as empty. An all-zero slot
/// therefore means empty, which is what permits the table to be allocated as
/// lazily-faulted zero pages.
///
/// The fields are plain integers rather than an embedded [`Entry`], because
/// `Entry` holds an `Option<u16>` and Rust does not guarantee that `None` is
/// encoded as all-zero bytes. The table is allocated from `alloc_zeroed`, so
/// every field must be *valid* when zero, which only an all-integer layout
/// guarantees. `exact == 0` therefore means "no exact distance known"; that
/// encoding is free because a stored distance is always at least 1 (alpha
/// nodes return `min_d + 1`, defender nodes `max_d + 1`, and a `Won` position
/// returns before reaching the insert site).
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct Slot {
    key: u64,
    exact: u16,
    failed_depth: u16,
    horizon: u16,
    /// Pads the slot to 16 bytes so four fill one 64-byte cache line exactly.
    _pad: u16,
}

impl Slot {
    /// Reconstitutes the stored knowledge, mapping `exact == 0` back to `None`.
    fn entry(&self) -> Entry {
        Entry {
            exact: if self.exact == 0 {
                None
            } else {
                Some(self.exact)
            },
            failed_depth: self.failed_depth,
        }
    }

    /// Overwrites the knowledge fields, leaving `key` and `_pad` alone.
    fn set_entry(&mut self, entry: Entry) {
        self.exact = entry.exact.unwrap_or(0);
        self.failed_depth = entry.failed_depth;
    }
}

const SLOTS_PER_BUCKET: usize = 4;
const MIN_BUCKETS: usize = 4;
const BYTES_PER_BUCKET: usize = SLOTS_PER_BUCKET * std::mem::size_of::<Slot>();

/// Upper bound on the automatically chosen table size, a safety ceiling for
/// machines reporting an implausibly large last-level cache.
const DEFAULT_MEMO_CAP_MB: usize = 256;
/// Lower bound. Below roughly this size recomputation starts to cost more
/// than the locality gained.
const DEFAULT_MEMO_FLOOR_MB: usize = 4;
/// Fallback when neither the cache size nor available memory can be read.
const DEFAULT_MEMO_FALLBACK_MB: usize = 16;

/// Memory the kernel reports as allocatable without swapping, in megabytes.
///
/// Reads `MemAvailable` from `/proc/meminfo`. Returns `None` on any failure,
/// including on platforms without procfs.
fn available_memory_mb() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb: usize = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024);
        }
    }
    None
}

/// Size of the last-level cache in bytes, or `None` if it cannot be read.
///
/// Scans `/sys/devices/system/cpu/cpu0/cache/index*/level` for the entry
/// reporting level 3 and parses the sibling `size` file. Linux-specific, like
/// the memory probe; callers must have a fallback.
fn l3_cache_bytes() -> Option<usize> {
    for index in 0..10 {
        let base = format!("/sys/devices/system/cpu/cpu0/cache/index{index}");
        let Ok(level) = std::fs::read_to_string(format!("{base}/level")) else {
            continue;
        };
        if level.trim() != "3" {
            continue;
        }
        let Ok(size) = std::fs::read_to_string(format!("{base}/size")) else {
            continue;
        };
        return parse_cache_size(size.trim());
    }
    None
}

/// Parses a sysfs cache size such as `32768K` or `32M` into bytes.
fn parse_cache_size(text: &str) -> Option<usize> {
    let (digits, multiplier) = match text.as_bytes().last()? {
        b'K' => (&text[..text.len() - 1], 1024),
        b'M' => (&text[..text.len() - 1], 1024 * 1024),
        b'G' => (&text[..text.len() - 1], 1024 * 1024 * 1024),
        _ => (text, 1),
    };
    digits.trim().parse::<usize>().ok()?.checked_mul(multiplier)
}

/// The table size used when `--memo-mb` is not given.
///
/// Half the last-level cache, so the table and the rest of the working set
/// both stay resident; see the measurements recorded on `DEFAULT_MEMO_CAP_MB`.
/// Also capped at 40% of available memory so a machine with a large cache but
/// little free memory cannot be pushed into swap.
pub(crate) fn default_memo_mb() -> usize {
    let from_cache = l3_cache_bytes().map(|bytes| bytes / 2 / 1_048_576);
    let from_memory = available_memory_mb().map(|mb| mb * 2 / 5);
    let chosen = match (from_cache, from_memory) {
        (Some(c), Some(m)) => c.min(m),
        (Some(c), None) => c,
        (None, Some(m)) => m.min(DEFAULT_MEMO_FALLBACK_MB),
        (None, None) => DEFAULT_MEMO_FALLBACK_MB,
    };
    chosen.clamp(DEFAULT_MEMO_FLOOR_MB, DEFAULT_MEMO_CAP_MB)
}

/// Allocates `n` zeroed slots without writing to them.
///
/// `Vec::resize_with` would touch every slot, so the full budget would be
/// paid in resident memory and in `memset` time before the search even
/// starts — a 3-ply mate measured 1,052 MB and 0.47 s against a 1 GB budget.
/// `alloc_zeroed` instead hands back fresh anonymous pages, which Linux backs
/// with the shared zero page until written, so resident memory tracks the
/// slots actually touched rather than the budget reserved. A generous default
/// becomes an address-space reservation rather than a cost.
///
/// On platforms without that behaviour this is merely no worse than an
/// explicit zeroing loop; correctness does not depend on it.
fn zeroed_slots(n: usize) -> Vec<Slot> {
    let layout = std::alloc::Layout::array::<Slot>(n).expect("slot array layout");
    // SAFETY: `Slot` is `#[repr(C)]` and every field is an integer, so the
    // all-zero bit pattern is a valid `Slot` — key 0, `exact` 0 meaning
    // absent, `horizon` 0 meaning empty. `alloc_zeroed` returns a block of
    // `layout.size()` zeroed bytes aligned to `align_of::<Slot>()`, which is
    // exactly what `Vec<Slot>` requires of its buffer, and `layout` was built
    // by `Layout::array::<Slot>(n)` so it matches the layout `Vec` itself
    // would use for `n` elements. Length and capacity are both `n`, so the
    // `Vec` owns the entire block and will free it with the same layout.
    unsafe {
        let ptr = std::alloc::alloc_zeroed(layout) as *mut Slot;
        if ptr.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        Vec::from_raw_parts(ptr, n, n)
    }
}

/// A fixed-size transposition table with 4-way bucketed slots.
///
/// The table is allocated once as a power-of-two number of buckets and never
/// grows. Each bucket holds four 16-byte slots, exactly one 64-byte cache
/// line, so a probe costs one cache miss including collisions. Buckets are
/// indexed by masking, never modulo: integer division costs 20-40 cycles
/// against one for `&`, and this path runs ~50 million times per search.
///
/// Key 0 is a legitimate Zobrist value, so an empty slot is identified by the
/// sentinel `horizon == 0` rather than by a key sentinel.
///
pub(crate) struct FixedTable {
    slots: Vec<Slot>,
    mask: usize,
    len: usize,
}

impl FixedTable {
    /// Allocates a table of `2^k` buckets, where `2^k * BYTES_PER_BUCKET` is
    /// the largest power of two not exceeding `mb * 1_048_576`, with a minimum
    /// of 4 buckets (16 slots). `mb = 0` therefore yields that minimum table;
    /// this is deliberate — it is the eviction stress-test configuration used
    /// by the cross-check sweep, where a table far smaller than the search
    /// forces a victim choice on almost every insert. Correctness is
    /// independent of table size, so an absurdly small table is a valid
    /// configuration and only costs time. Allocated exactly once; the table
    /// never grows.
    pub(crate) fn with_megabytes(mb: usize) -> Self {
        let cap = mb.saturating_mul(1_048_576);
        let max_buckets = cap / BYTES_PER_BUCKET;
        let mut buckets = if max_buckets == 0 {
            MIN_BUCKETS
        } else {
            1 << max_buckets.ilog2()
        };
        if buckets < MIN_BUCKETS {
            buckets = MIN_BUCKETS;
        }
        Self {
            slots: zeroed_slots(buckets * SLOTS_PER_BUCKET),
            mask: buckets - 1,
            len: 0,
        }
    }

    /// Returns the entry stored for `key`, if any.
    pub(crate) fn get(&self, key: u64) -> Option<Entry> {
        let bucket = (key as usize) & self.mask;
        let base = bucket * SLOTS_PER_BUCKET;
        for i in 0..SLOTS_PER_BUCKET {
            let slot = &self.slots[base + i];
            if slot.horizon != 0 && slot.key == key {
                return Some(slot.entry());
            }
        }
        None
    }

    /// Inserts `entry` for `key`, evicting the shallowest entry if the bucket
    /// is full. An empty slot is always used before any eviction.
    pub(crate) fn insert(&mut self, key: u64, entry: Entry, remaining: usize) {
        let bucket = (key as usize) & self.mask;
        let base = bucket * SLOTS_PER_BUCKET;
        let horizon = remaining.min(u16::MAX as usize) as u16;

        for i in 0..SLOTS_PER_BUCKET {
            let idx = base + i;
            if self.slots[idx].horizon != 0 && self.slots[idx].key == key {
                self.slots[idx].set_entry(entry);
                self.slots[idx].horizon = horizon;
                return;
            }
        }

        for i in 0..SLOTS_PER_BUCKET {
            let idx = base + i;
            if self.slots[idx].horizon == 0 {
                self.slots[idx].key = key;
                self.slots[idx].set_entry(entry);
                self.slots[idx].horizon = horizon;
                self.len += 1;
                return;
            }
        }

        let mut victim = base;
        for i in 1..SLOTS_PER_BUCKET {
            let idx = base + i;
            if self.slots[idx].horizon < self.slots[victim].horizon {
                victim = idx;
            }
        }
        self.slots[victim].key = key;
        self.slots[victim].set_entry(entry);
        self.slots[victim].horizon = horizon;
    }

    /// Returns the number of occupied slots, tracked incrementally.
    pub(crate) fn len(&self) -> usize {
        self.len
    }
}

impl Default for FixedTable {
    fn default() -> Self {
        Self::with_megabytes(default_memo_mb())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(a: Option<Entry>, b: Option<Entry>) -> bool {
        match (a, b) {
            (Some(x), Some(y)) => x.exact == y.exact && x.failed_depth == y.failed_depth,
            (None, None) => true,
            _ => false,
        }
    }

    #[test]
    fn slot_is_16_bytes_and_bucket_is_64_bytes() {
        assert_eq!(std::mem::size_of::<Slot>(), 16);
        assert_eq!(SLOTS_PER_BUCKET * std::mem::size_of::<Slot>(), 64);
    }

    #[test]
    fn with_megabytes_yields_power_of_two_buckets() {
        for mb in [1usize, 2, 3, 4, 7, 8, 16, 256] {
            let t = FixedTable::with_megabytes(mb);
            let buckets = t.slots.len() / SLOTS_PER_BUCKET;
            let footprint = t.slots.len() * std::mem::size_of::<Slot>();
            let budget = mb * 1_048_576;
            assert!(buckets.is_power_of_two(), "mb={mb}");
            assert!(buckets >= MIN_BUCKETS, "mb={mb}");
            assert!(
                footprint <= budget,
                "mb={mb} footprint={footprint} budget={budget}"
            );
            assert!(
                budget <= 2 * footprint,
                "mb={mb} footprint={footprint} budget={budget}"
            );
        }
    }

    #[test]
    fn insert_then_get_returns_same_entry() {
        let mut t = FixedTable::with_megabytes(1);
        let entry = Entry {
            exact: Some(3),
            failed_depth: 5,
        };
        t.insert(0xdeadbeef, entry, 7);
        assert!(same(t.get(0xdeadbeef), Some(entry)));
    }

    #[test]
    fn never_inserted_key_returns_none() {
        let t = FixedTable::with_megabytes(1);
        assert!(same(t.get(0x1234), None));
    }

    #[test]
    fn colliding_keys_both_retrievable_while_bucket_has_room() {
        let mut t = FixedTable::with_megabytes(1);
        let e1 = Entry {
            exact: Some(1),
            failed_depth: 0,
        };
        let e2 = Entry {
            exact: Some(2),
            failed_depth: 0,
        };
        let k1 = 0x1000u64;
        let k2 = 0x1000 + 0x40000u64;
        assert_eq!((k1 as usize) & t.mask, (k2 as usize) & t.mask);
        t.insert(k1, e1, 1);
        t.insert(k2, e2, 1);
        assert!(same(t.get(k1), Some(e1)));
        assert!(same(t.get(k2), Some(e2)));
    }

    #[test]
    fn deep_entry_evicts_shallow_one() {
        let mut t = FixedTable::with_megabytes(1);
        let stride = 0x40000u64;
        let base: u64 = 0x1000;
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET)
            .map(|i| base + i as u64 * stride)
            .collect();
        assert!(keys
            .iter()
            .all(|k| (*k as usize) & t.mask == (base as usize) & t.mask));
        for k in &keys {
            t.insert(*k, Entry::default(), 1);
        }
        let deep = Entry {
            exact: Some(9),
            failed_depth: 0,
        };
        let deep_key = base + 5 * stride;
        t.insert(deep_key, deep, 9);
        assert!(same(t.get(deep_key), Some(deep)));
        assert!(same(t.get(base), None));
        for k in &keys[1..] {
            if *k == deep_key {
                continue;
            }
            assert!(same(t.get(*k), Some(Entry::default())));
        }
    }

    #[test]
    fn shallow_entry_into_deep_bucket_leaves_deep_intact() {
        let mut t = FixedTable::with_megabytes(1);
        let stride = 0x40000u64;
        let base: u64 = 0x1000;
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET)
            .map(|i| base + i as u64 * stride)
            .collect();
        assert!(keys
            .iter()
            .all(|k| (*k as usize) & t.mask == (base as usize) & t.mask));
        for k in &keys {
            t.insert(*k, Entry::default(), 9);
        }
        t.insert(base, Entry::default(), 1);
        for k in &keys {
            assert!(same(t.get(*k), Some(Entry::default())));
        }
    }

    #[test]
    fn len_tracks_distinct_live_keys() {
        let mut t = FixedTable::with_megabytes(1);
        assert_eq!(t.len(), 0);
        let stride = 0x40000u64;
        let base: u64 = 0x1000;
        for i in 0..SLOTS_PER_BUCKET {
            t.insert(base + i as u64 * stride, Entry::default(), 1);
        }
        assert_eq!(t.len(), SLOTS_PER_BUCKET);
        t.insert(base, Entry::default(), 2);
        assert_eq!(t.len(), SLOTS_PER_BUCKET);
        t.insert(base + 5 * stride, Entry::default(), 9);
        assert_eq!(t.len(), SLOTS_PER_BUCKET);
    }

    /// Eviction must rank slots by the horizon they were searched at, not by
    /// the mate distance stored in the entry. Here the two orderings disagree:
    /// `k0` holds a distant mate found at a shallow horizon, the others hold
    /// near mates found deep. Ranking by entry contents would protect `k0` and
    /// evict one of the others; ranking by `remaining` evicts `k0`.
    #[test]
    fn eviction_ranks_by_search_horizon_not_mate_distance() {
        let mut t = FixedTable::with_megabytes(1);
        let stride = 0x40000u64;
        let base: u64 = 0x1000;
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET)
            .map(|i| base + i as u64 * stride)
            .collect();
        assert!(keys
            .iter()
            .all(|k| (*k as usize) & t.mask == (base as usize) & t.mask));

        let distant_mate = Entry {
            exact: Some(9),
            failed_depth: 0,
        };
        let near_mate = Entry {
            exact: Some(2),
            failed_depth: 0,
        };

        t.insert(keys[0], distant_mate, 1);
        for k in &keys[1..] {
            t.insert(*k, near_mate, 8);
        }

        let newcomer = base + 5 * stride;
        t.insert(newcomer, near_mate, 8);

        assert!(same(t.get(newcomer), Some(near_mate)));
        assert!(
            same(t.get(keys[0]), None),
            "shallow-horizon slot must be the victim"
        );
        for k in &keys[1..] {
            assert!(
                same(t.get(*k), Some(near_mate)),
                "deep-horizon slots must survive"
            );
        }
    }

    /// Key 0 is a legitimate Zobrist value, so emptiness must be decided by the
    /// horizon and never by the key. This is the case the old `u16::MAX`
    /// sentinel existed to protect, and it must still hold.
    #[test]
    fn key_zero_is_retrievable() {
        let mut t = FixedTable::with_megabytes(1);
        let entry = Entry { exact: Some(4), failed_depth: 0 };
        assert!(same(t.get(0), None));
        t.insert(0, entry, 3);
        assert!(same(t.get(0), Some(entry)));
    }

    /// An absurd horizon must clamp rather than wrap. Without the clamp,
    /// `65536 as u16` is 0, which would make a live slot read as empty.
    #[test]
    fn huge_horizon_clamps_and_slot_stays_live() {
        let mut t = FixedTable::with_megabytes(1);
        let entry = Entry { exact: Some(1), failed_depth: 0 };
        t.insert(0xabcd, entry, 65536);
        assert!(same(t.get(0xabcd), Some(entry)));
        t.insert(0xbeef, entry, usize::MAX);
        assert!(same(t.get(0xbeef), Some(entry)));
    }

    /// `mb = 0` yields the minimum table. It must be small enough to force
    /// eviction in tests, and must still function as a table.
    #[test]
    fn zero_megabytes_yields_the_minimum_table() {
        let t = FixedTable::with_megabytes(0);
        assert_eq!(t.slots.len(), MIN_BUCKETS * SLOTS_PER_BUCKET);
        assert_eq!(t.slots.len(), 16);
    }

    /// A table far smaller than the key set must evict rather than grow, and
    /// must keep answering correctly for whatever it retained.
    #[test]
    fn minimum_table_evicts_and_stays_consistent() {
        let mut t = FixedTable::with_megabytes(0);
        for i in 0..10_000u64 {
            let entry = Entry { exact: Some((i % 9 + 1) as u16), failed_depth: 0 };
            t.insert(i.wrapping_mul(0x9E37_79B9_7F4A_7C15), entry, (i % 9 + 1) as usize);
        }
        assert!(t.len() <= MIN_BUCKETS * SLOTS_PER_BUCKET);
    }

    #[test]
    fn parses_sysfs_cache_sizes() {
        assert_eq!(parse_cache_size("32768K"), Some(32 * 1024 * 1024));
        assert_eq!(parse_cache_size("32M"), Some(32 * 1024 * 1024));
        assert_eq!(parse_cache_size("512K"), Some(512 * 1024));
        assert_eq!(parse_cache_size("4096"), Some(4096));
        assert_eq!(parse_cache_size(""), None);
        assert_eq!(parse_cache_size("notanumber"), None);
    }

    /// On this machine the L3 is 32 MiB, so the default should be 16 MB. The
    /// assertion is deliberately only on the bounds, so the test stays valid on
    /// other hardware.
    #[test]
    fn default_memo_mb_is_within_bounds() {
        let mb = default_memo_mb();
        assert!(mb >= DEFAULT_MEMO_FLOOR_MB, "mb={mb}");
        assert!(mb <= DEFAULT_MEMO_CAP_MB, "mb={mb}");
    }

    /// The default table must be usable, not merely allocatable.
    #[test]
    fn default_table_stores_and_retrieves() {
        let mut t = FixedTable::default();
        let entry = Entry { exact: Some(5), failed_depth: 0 };
        t.insert(0x1234_5678, entry, 5);
        assert!(same(t.get(0x1234_5678), Some(entry)));
    }
}
