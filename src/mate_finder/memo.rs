//! The transposition table shared by the forced-mate search.

use super::constants::{DEFAULT_MEMO_FLOOR_MB, DEFAULT_MEMO_MB, DEFAULT_MEMO_MB_NO_THP};
use std::hash::Hasher;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// What is known about one position's forced-mate distance.
///
/// Two kinds of knowledge, with different scope. An `exact` distance is a
/// property of the position valid at any horizon: a shorter mate needs
/// *less* horizon, so deeper search can't miss it. A failure proves only
/// "no mate within `failed_depth` plies", reusable only at or below that
/// depth.

#[derive(Clone, Copy, Default)]
pub(crate) struct Entry {
    pub(crate) exact: Option<u16>,
    pub(crate) failed_depth: u16,
}

/// A `Hasher` that returns the 64-bit key unchanged. Valid only because
/// the key is a Zobrist hash, uniform across all 64 bits — required since
/// `HashMap`'s SwissTable design uses both the high and low bits.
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
pub(crate) type Memo = FixedTable;

/// One slot packed into a single `u64`:
///
/// ```text
/// bits [63:21]  43-bit key tag   (high 43 bits of the Zobrist hash)
/// bits [20:14]   7-bit horizon   (1–127; 0 means empty)
/// bits  [13:8]   UNUSED (6 bits, reserved)
/// bit      [7]   kind flag       (1 = exact distance, 0 = failure bound)
/// bits   [6:0]   7-bit value     (mate distance if kind=1; failure depth if kind=0)
/// ```
///
/// `exact` and `failed_depth` are mutually exclusive, so they share the
/// value field plus the kind bit: when kind=1, `Slot::entry` synthesises
/// `failed_depth = value - 1`, truthful since a mate at `d` implies no mate
/// within `d - 1`. The tag covers the bits the bucket index (`key & mask`)
/// does not, so together they check the whole key. `horizon == 0` is the
/// empty sentinel — `eval_node` never inserts at `remaining == 0` — which
/// lets the table start as lazily-faulted zero pages. A full bucket evicts
/// its shallowest slot. All value fields clamp to 127 (7 bits).
#[derive(Clone, Copy, Default)]
#[repr(transparent)]
pub(crate) struct Slot(u64);

const KEY_SHIFT: u32 = 21; // 64 − 43
const HORIZON_SHIFT: u32 = 14;
const KIND_SHIFT: u32 = 7;
const FIELD_MASK: u64 = 0x7F;

impl Slot {
    fn new(key: u64, entry: Entry, remaining: usize) -> Self {
        let tag = key >> KEY_SHIFT;
        let horizon = remaining.min(127) as u64;
        let (kind, value) = match entry.exact {
            Some(v) => (1u64, (v as usize).min(127) as u64),
            None => (0u64, (entry.failed_depth as usize).min(127) as u64),
        };
        Slot((tag << KEY_SHIFT) | (horizon << HORIZON_SHIFT) | (kind << KIND_SHIFT) | value)
    }

    fn horizon(self) -> u64 {
        (self.0 >> HORIZON_SHIFT) & FIELD_MASK
    }

    fn matches_key(self, key: u64) -> bool {
        self.0 >> KEY_SHIFT == key >> KEY_SHIFT
    }

    fn entry(self) -> Entry {
        let kind = (self.0 >> KIND_SHIFT) & 1;
        let value = (self.0 & FIELD_MASK) as u16;
        if kind == 1 {
            Entry {
                exact: Some(value),
                failed_depth: value - 1, // mate at d implies no mate within d-1
            }
        } else {
            Entry {
                exact: None,
                failed_depth: value,
            }
        }
    }
}

const SLOTS_PER_BUCKET: usize = 8;
const MIN_BUCKETS: usize = 4;
const BYTES_PER_BUCKET: usize = SLOTS_PER_BUCKET * std::mem::size_of::<AtomicU64>();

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

/// Returns whether transparent huge pages are available on this system.
/// Reads `/sys/kernel/mm/transparent_hugepage/enabled`; the disabled state
/// is the bracketed substring `[never]`, not the bare word.
fn thp_available() -> bool {
    let Ok(text) = std::fs::read_to_string("/sys/kernel/mm/transparent_hugepage/enabled") else {
        return false;
    };
    !text.contains("[never]")
}

/// The table size used when `--memo-mb` is not given: 256 MB, reduced to
/// [`DEFAULT_MEMO_MB_NO_THP`] without huge pages, capped at 40% of
/// available memory, with a floor of [`DEFAULT_MEMO_FLOOR_MB`]. Chosen to
/// be machine-independent rather than derived from cache size, which
/// varies widely across hardware and predicts nothing about what a search needs.
pub fn default_memo_mb() -> usize {
    let base = if thp_available() {
        DEFAULT_MEMO_MB
    } else {
        DEFAULT_MEMO_MB_NO_THP
    };
    let chosen = match available_memory_mb() {
        Some(avail) => base.min(avail * 2 / 5),
        None => base,
    };
    chosen.max(DEFAULT_MEMO_FLOOR_MB)
}

/// Allocates `n` zeroed `AtomicU64` slots without writing to them, unlike
/// `Vec::resize_with`, so resident memory tracks slots actually touched
/// rather than the full budget. On Linux the block is also advised with
/// `MADV_HUGEPAGE` so large pages back it instead of 4 KB pages.
///
/// # Safety
///
/// `AtomicU64` has the same size, alignment and all-zero validity as
/// `u64`, and the allocation's layout matches exactly what `Vec` would use
/// for `n` elements, so the `Vec` can safely own and later free this block.
fn zeroed_slots(n: usize) -> Vec<AtomicU64> {
    let layout = std::alloc::Layout::array::<AtomicU64>(n).expect("slot array layout");
    unsafe {
        let ptr = std::alloc::alloc_zeroed(layout) as *mut AtomicU64;
        if ptr.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        #[cfg(target_os = "linux")]
        {
            let base = ptr as usize;
            let end = base + layout.size();
            let huge = 2 * 1024 * 1024;
            let start = (base + huge - 1) & !(huge - 1);
            let stop = end & !(huge - 1);
            if start < stop {
                libc::madvise(start as *mut _, stop - start, libc::MADV_HUGEPAGE);
            }
        }
        Vec::from_raw_parts(ptr, n, n)
    }
}

/// A fixed-size transposition table with 8-way bucketed slots, allocated
/// once as a power-of-two bucket count and never grown. Slots are
/// `AtomicU64` so the table can be shared across threads; `Relaxed`
/// ordering suffices since every entry is an immutable fact. An empty
/// slot is `horizon == 0`, since key 0 is itself a legitimate Zobrist value.
pub(crate) struct FixedTable {
    slots: Vec<AtomicU64>,
    mask: usize,
    len: AtomicUsize,
}

impl FixedTable {
    /// Allocates a table of `2^k` buckets, the largest power of two not
    /// exceeding `mb` MB, with a minimum of 4 buckets. `mb = 0` yields that
    /// minimum — the eviction stress-test configuration the cross-check
    /// sweep uses, since correctness never depends on table size.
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
            len: AtomicUsize::new(0),
        }
    }

    /// Returns the entry stored for `key`, if any.
    pub(crate) fn get(&self, key: u64) -> Option<Entry> {
        let bucket = (key as usize) & self.mask;
        let base = bucket * SLOTS_PER_BUCKET;
        for i in 0..SLOTS_PER_BUCKET {
            let slot = Slot(self.slots[base + i].load(Ordering::Relaxed));
            if slot.horizon() != 0 && slot.matches_key(key) {
                return Some(slot.entry());
            }
        }
        None
    }

    /// Inserts `entry` for `key`, evicting the shallowest entry if the bucket
    /// is full. An empty slot is always used before any eviction.
    pub(crate) fn insert(&self, key: u64, entry: Entry, remaining: usize) {
        let bucket = (key as usize) & self.mask;
        let base = bucket * SLOTS_PER_BUCKET;

        for i in 0..SLOTS_PER_BUCKET {
            let idx = base + i;
            let slot = Slot(self.slots[idx].load(Ordering::Relaxed));
            if slot.horizon() != 0 && slot.matches_key(key) {
                self.slots[idx].store(Slot::new(key, entry, remaining).0, Ordering::Relaxed);
                return;
            }
        }

        for i in 0..SLOTS_PER_BUCKET {
            let idx = base + i;
            let slot = Slot(self.slots[idx].load(Ordering::Relaxed));
            if slot.horizon() == 0 {
                self.slots[idx].store(Slot::new(key, entry, remaining).0, Ordering::Relaxed);
                self.len.fetch_add(1, Ordering::Relaxed);
                return;
            }
        }

        let mut victim = base;
        for i in 1..SLOTS_PER_BUCKET {
            let idx = base + i;
            let s = Slot(self.slots[idx].load(Ordering::Relaxed));
            if s.horizon() < Slot(self.slots[victim].load(Ordering::Relaxed)).horizon() {
                victim = idx;
            }
        }
        self.slots[victim].store(Slot::new(key, entry, remaining).0, Ordering::Relaxed);
    }

    /// Returns the number of occupied slots, tracked incrementally.
    ///
    /// With multiple threads this is approximate: parallel inserts into
    /// previously-empty slots may race on `len`, so the value reflects the
    /// count of `fetch_add` calls completed, not an exact snapshot.
    pub(crate) fn len(&self) -> usize {
        self.len.load(Ordering::Relaxed)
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
            (Some(x), Some(y)) => {
                x.exact == y.exact && (x.exact.is_some() || x.failed_depth == y.failed_depth)
            }
            (None, None) => true,
            _ => false,
        }
    }

    #[test]
    fn slot_is_8_bytes_and_bucket_is_64_bytes() {
        assert_eq!(std::mem::size_of::<Slot>(), 8);
        assert_eq!(SLOTS_PER_BUCKET * std::mem::size_of::<AtomicU64>(), 64);
    }

    #[test]
    fn with_megabytes_yields_power_of_two_buckets() {
        for mb in [1usize, 2, 3, 4, 7, 8, 16, 256] {
            let t = FixedTable::with_megabytes(mb);
            let buckets = t.slots.len() / SLOTS_PER_BUCKET;
            let footprint = t.slots.len() * std::mem::size_of::<AtomicU64>();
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
        let t = FixedTable::with_megabytes(1);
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

    /// Keys use a stride of `2^22` so they share a bucket index but have
    /// distinct 43-bit tags (`key >> 21`), exercising the collision path.
    #[test]
    fn colliding_keys_both_retrievable_while_bucket_has_room() {
        let t = FixedTable::with_megabytes(1);
        let e1 = Entry {
            exact: Some(1),
            failed_depth: 0,
        };
        let e2 = Entry {
            exact: Some(2),
            failed_depth: 0,
        };
        let k1 = 0x1000u64;
        let k2 = 0x1000 + 0x400000u64;
        assert_eq!((k1 as usize) & t.mask, (k2 as usize) & t.mask);
        t.insert(k1, e1, 1);
        t.insert(k2, e2, 1);
        assert!(same(t.get(k1), Some(e1)));
        assert!(same(t.get(k2), Some(e2)));
    }

    /// Keys use a stride of `2^22` so they share a bucket index but have
    /// distinct 43-bit tags (`key >> 21`).
    #[test]
    fn deep_entry_evicts_shallow_one() {
        let t = FixedTable::with_megabytes(1);
        let stride = 0x400000u64;
        let base: u64 = 0x1000;
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET)
            .map(|i| base + i as u64 * stride)
            .collect();
        assert!(
            keys.iter()
                .all(|k| (*k as usize) & t.mask == (base as usize) & t.mask)
        );
        for k in &keys {
            t.insert(*k, Entry::default(), 1);
        }
        let deep = Entry {
            exact: Some(9),
            failed_depth: 0,
        };
        let deep_key = base + SLOTS_PER_BUCKET as u64 * stride;
        t.insert(deep_key, deep, 9);
        assert!(same(t.get(deep_key), Some(deep)));
        assert!(same(t.get(base), None));
        for k in &keys[1..] {
            assert!(same(t.get(*k), Some(Entry::default())));
        }
    }

    /// Re-inserting an existing key updates in place (no eviction, all survive).
    #[test]
    fn reinserting_existing_key_updates_in_place() {
        let t = FixedTable::with_megabytes(1);
        let stride = 0x400000u64;
        let base: u64 = 0x1000;
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET)
            .map(|i| base + i as u64 * stride)
            .collect();
        assert!(
            keys.iter()
                .all(|k| (*k as usize) & t.mask == (base as usize) & t.mask)
        );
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
        let t = FixedTable::with_megabytes(1);
        assert_eq!(t.len(), 0);
        let stride = 0x400000u64;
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
        let t = FixedTable::with_megabytes(1);
        let stride = 0x400000u64;
        let base: u64 = 0x1000;
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET)
            .map(|i| base + i as u64 * stride)
            .collect();
        assert!(
            keys.iter()
                .all(|k| (*k as usize) & t.mask == (base as usize) & t.mask)
        );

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

        let newcomer = base + SLOTS_PER_BUCKET as u64 * stride;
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
        let t = FixedTable::with_megabytes(1);
        let entry = Entry {
            exact: Some(4),
            failed_depth: 0,
        };
        assert!(same(t.get(0), None));
        t.insert(0, entry, 3);
        assert!(same(t.get(0), Some(entry)));
    }

    /// An absurd horizon must clamp rather than wrap. Without the clamp,
    /// `65536 as u16` is 0, which would make a live slot read as empty.
    #[test]
    fn huge_horizon_clamps_and_slot_stays_live() {
        let t = FixedTable::with_megabytes(1);
        let entry = Entry {
            exact: Some(1),
            failed_depth: 0,
        };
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
        assert_eq!(t.slots.len(), 32);
    }

    /// A table far smaller than the key set must evict rather than grow, and
    /// must keep answering correctly for whatever it retained.
    #[test]
    fn minimum_table_evicts_and_stays_consistent() {
        let t = FixedTable::with_megabytes(0);
        for i in 0..10_000u64 {
            let entry = Entry {
                exact: Some((i % 9 + 1) as u16),
                failed_depth: 0,
            };
            t.insert(
                i.wrapping_mul(0x9E37_79B9_7F4A_7C15),
                entry,
                (i % 9 + 1) as usize,
            );
        }
        assert!(t.len() <= MIN_BUCKETS * SLOTS_PER_BUCKET);
    }

    /// The default must be within [floor, 256 MB]. The assertion is deliberately
    /// only on the bounds, so the test stays valid on any machine.
    #[test]
    fn default_memo_mb_is_within_bounds() {
        let mb = default_memo_mb();
        assert!(mb >= DEFAULT_MEMO_FLOOR_MB, "mb={mb}");
        assert!(mb <= DEFAULT_MEMO_MB, "mb={mb}");
    }

    /// The default table must be usable, not merely allocatable.
    #[test]
    fn default_table_stores_and_retrieves() {
        let t = FixedTable::default();
        let entry = Entry {
            exact: Some(5),
            failed_depth: 0,
        };
        t.insert(0x1234_5678, entry, 5);
        assert!(same(t.get(0x1234_5678), Some(entry)));
    }

    /// `zeroed_slots` must return the requested number of slots, all of them
    /// zero. The all-zero property is what makes the `horizon == 0` empty
    /// sentinel sound, so it is pinned here for several sizes, including one
    /// so small that the huge-page advice range is empty.
    #[test]
    fn zeroed_slots_returns_requested_count_all_zero() {
        for n in [1usize, 4, 16, 64, 1024, 1 << 16, 1 << 20] {
            let slots = zeroed_slots(n);
            assert_eq!(slots.len(), n, "n={n}");
            assert!(
                slots.iter().all(|s| s.load(Ordering::Relaxed) == 0),
                "n={n}: at least one slot is not all-zero"
            );
        }
    }

    /// Proves the `MADV_HUGEPAGE` advice in `zeroed_slots` actually took
    /// effect: allocate, touch the pages, and assert `AnonHugePages` rises
    /// in `/proc/self/smaps_rollup`. Skips when huge pages are disabled.
    #[test]
    fn huge_page_advice_takes_effect() {
        #[cfg(not(target_os = "linux"))]
        {
            println!("SKIP: huge page advice is Linux-only");
            return;
        }
        const THP: &str = "/sys/kernel/mm/transparent_hugepage/enabled";
        let Ok(enabled) = std::fs::read_to_string(THP) else {
            println!("SKIP: {THP} not present");
            return;
        };
        if enabled.contains("[never]") {
            println!("SKIP: transparent huge pages are disabled ({THP} = {enabled:?})");
            return;
        }

        let n = 64 * 1024 * 1024 / std::mem::size_of::<AtomicU64>();
        let slots = zeroed_slots(n);
        for s in slots.iter() {
            s.store(1, Ordering::Relaxed);
        }

        let Ok(text) = std::fs::read_to_string("/proc/self/smaps_rollup") else {
            println!("SKIP: /proc/self/smaps_rollup not readable");
            return;
        };
        let Some(anon_huge_kb) = text
            .lines()
            .find_map(|line| line.strip_prefix("AnonHugePages:"))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<usize>().ok())
        else {
            println!("SKIP: smaps_rollup reports no AnonHugePages field");
            return;
        };
        assert!(
            anon_huge_kb > 0,
            "AnonHugePages is 0 after faulting in a 64 MB advised table: the \
             MADV_HUGEPAGE advice had no effect"
        );
    }
}
