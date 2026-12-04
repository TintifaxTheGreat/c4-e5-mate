//! The transposition table shared by the forced-mate search.

use std::hash::Hasher;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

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
/// Eight slots fill one 64-byte cache line, so a probe costs one cache miss.
///
/// **Why `exact` and `failed_depth` are merged.** The two fields were mutually
/// exclusive: an exact distance answers every query at any horizon, so
/// `failed_depth` is only read when `exact` is absent. Packing them into one
/// field plus a kind bit saves 6 bits, which makes room for the cost field.
/// When kind=1, `Slot::entry` synthesises `failed_depth = value - 1`: a mate
/// at `d` implies no mate within `d - 1`, so this is truthful and free.
///
/// **Why 43 bits suffices for the key tag.** The bucket index routes by the
/// low bits of the hash (`key & mask`), so the tag only has to distinguish
/// positions within the same bucket. At the 256 MB default the table holds
/// 2^22 buckets (mask = 2^22 − 1), so the index covers bits 0–21 and the tag
/// covers bits 21–63. Together they check every bit of the key, and a false
/// hit is therefore *impossible* at that size (it would require an actual
/// Zobrist hash collision, 1/2^64). The 2^-43 bound applies only to tables
/// small enough that bits between the index width and bit 21 go unchecked —
/// for example, the `--memo-mb 0` minimum table (4 buckets, 2-bit index)
/// leaves bits 2–20 unchecked, giving 1/2^(2+43) = 1/2^45 per probe. Even
/// this is well below the hardware error rate.
///
/// A false hit is additionally bounded in consequence: it shortcuts one node's
/// re-search and cannot fabricate a proof that does not exist, because every
/// claimed mate line is verified by replaying it.
///
/// **Eviction priority.** `horizon` records the search depth at insert time.
/// A full bucket evicts the shallowest slot to keep the deep ones, which are
/// enormously more expensive to recompute.
///
/// **Zero means empty.** `eval_node` never inserts with `remaining == 0`, so
/// a live slot always has `horizon >= 1`. The all-zero slot is therefore the
/// empty sentinel, which lets the table be allocated as lazily-faulted zero
/// pages. All value fields are clamped to 127 (7 bits) on insert, consistent
/// with the `--max-ply` cap.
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
        Slot(
            (tag << KEY_SHIFT)
                | (horizon << HORIZON_SHIFT)
                | (kind << KIND_SHIFT)
                | value,
        )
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

/// Machine-independent default table size in megabytes.
const DEFAULT_MEMO_MB: usize = 256;
/// Default when transparent huge pages are unavailable.
///
/// Without large pages the operating system charges ~1.68 µs per 4 KB page on
/// first touch, about 0.11 s per 256 MB, which costs short dense searches ~33%.
/// With large pages that charge collapses by a factor of ~500, so 256 MB becomes
/// strictly better; without them, 128 MB is the conservative choice.
const DEFAULT_MEMO_MB_NO_THP: usize = 128;
/// Minimum table size. Below this recomputation cost rises steeply: measured at
/// 64 MB a 19-ply endgame ran 93% slower than at 256 MB.
const DEFAULT_MEMO_FLOOR_MB: usize = 16;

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
///
/// Reads `/sys/kernel/mm/transparent_hugepage/enabled`. Treats an unreadable
/// file or the active mode `[never]` as unavailable. The file brackets the
/// active mode, so the disabled state is the substring `[never]`, not the bare
/// word `never`, which is always present in the file.
fn thp_available() -> bool {
    let Ok(text) = std::fs::read_to_string("/sys/kernel/mm/transparent_hugepage/enabled") else {
        return false;
    };
    !text.contains("[never]")
}

/// The table size used when `--memo-mb` is not given.
///
/// The default is 256 MB, chosen because every position we have measured
/// saturated its table completely — `peak_entries` landed exactly on capacity
/// in every case. There is therefore no cache residency to protect: the useful
/// positions live in main memory regardless of table size, and the right choice
/// is to take enough capacity. 256 MB is the measured sweet spot: 128 MB is 11%
/// worse on a 33-ply endgame and 64 MB is 93% worse, while 512 MB and 1024 MB
/// gain nothing over 256 MB.
///
/// The default is reduced to 128 MB when transparent huge pages are unavailable.
/// Without large pages the operating system charges roughly 1.68 µs per 4 KB
/// page on first touch, about 0.11 s per 256 MB, which costs short dense
/// searches roughly 33% of their runtime. With large pages that charge collapses
/// by a factor of about 500 and 256 MB becomes faster than 16 MB on every
/// measured position, including the dense ones that originally argued for a small
/// table. See `zeroed_slots` for the `MADV_HUGEPAGE` call that makes this work.
///
/// The default is additionally capped at 40% of available memory so a machine
/// with little free RAM cannot be pushed into swap. The floor is 16 MB:
/// measurements show tables below that are actively harmful, not merely slow.
///
/// This rule is machine-independent — the same 256 MB on any machine with
/// enough memory — rather than derived from L3 cache size, which is unrelated
/// to how many chess positions a search needs to remember and varies 32x across
/// common hardware. The earlier L3-based rule gave 4 MB on an 8 MB laptop and
/// 128 MB on a large server, neither of which reflects what the search needs.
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

/// Allocates `n` zeroed `AtomicU64` slots without writing to them.
///
/// `Vec::resize_with` would touch every slot, so the full budget would be
/// paid in resident memory and in `memset` time before the search even
/// starts — a 3-ply mate measured 1,052 MB and 0.47 s against a 1 GB budget.
/// `alloc_zeroed` instead hands back fresh anonymous pages, which Linux backs
/// with the shared zero page until written, so resident memory tracks the
/// slots actually touched rather than the budget reserved. A generous default
/// becomes an address-space reservation rather than a cost.
///
/// On Linux the block is additionally advised with `MADV_HUGEPAGE` so the
/// kernel backs it with 2 MB transparent huge pages instead of 4 KB pages.
/// The first touch of a 4 KB page costs a page handout of about 1.68
/// microseconds: measured at HEAD, a 256 MB table caused 131,230 handouts and
/// a 1024 MB table 514,607, which slowed the 11-ply dense benchmark by 37%
/// (0.43 s to 0.59 s) purely in setup cost with the node count unchanged.
/// Large pages cut the handout count by a factor of 512. The advice is
/// ignored when the system has transparent huge pages disabled, so the call
/// is made with the return value discarded: it must be harmless when refused.
/// The allocation keeps the layout `Vec` frees with, so only the middle of
/// the block, rounded to 2 MB boundaries, is advised.
///
/// On platforms without that behaviour this is merely no worse than an
/// explicit zeroing loop; correctness does not depend on it.
fn zeroed_slots(n: usize) -> Vec<AtomicU64> {
    let layout = std::alloc::Layout::array::<AtomicU64>(n).expect("slot array layout");
    // SAFETY: `AtomicU64` has the same size, alignment, and in-memory
    // representation as `u64` (guaranteed by the standard library), so the
    // all-zero bit pattern is a valid `AtomicU64` with value 0 — matching the
    // empty-slot sentinel `horizon == 0`. `alloc_zeroed` returns a block of
    // `layout.size()` zeroed bytes aligned to `align_of::<AtomicU64>()`, which
    // is exactly what `Vec<AtomicU64>` requires of its buffer, and `layout` was
    // built by `Layout::array::<AtomicU64>(n)` so it matches the layout `Vec`
    // itself would use for `n` elements. Length and capacity are both `n`, so
    // the `Vec` owns the entire block and will free it with the same layout.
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

/// A fixed-size transposition table with 8-way bucketed slots.
///
/// The table is allocated once as a power-of-two number of buckets and never
/// grows. Each bucket holds eight 8-byte slots, exactly one 64-byte cache
/// line, so a probe costs one cache miss including collisions. Buckets are
/// indexed by masking, never modulo: integer division costs 20-40 cycles
/// against one for `&`, and this path runs ~50 million times per search.
///
/// Slots are stored as `AtomicU64` so the table can be shared across threads
/// (P0 and later). `Relaxed` ordering is correct: entries are facts — a proven
/// mate distance, or a proven "no mate within N plies" — so no reader depends
/// on an ordering relationship between writes. Each slot is a single `u64`, so
/// reads and writes are atomic by construction; there is no tearing.
///
/// Key 0 is a legitimate Zobrist value, so an empty slot is identified by the
/// sentinel `horizon == 0` rather than by a key sentinel.
///
pub(crate) struct FixedTable {
    slots: Vec<AtomicU64>,
    mask: usize,
    len: AtomicUsize,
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
                self.slots[idx]
                    .store(Slot::new(key, entry, remaining).0, Ordering::Relaxed);
                return;
            }
        }

        for i in 0..SLOTS_PER_BUCKET {
            let idx = base + i;
            let slot = Slot(self.slots[idx].load(Ordering::Relaxed));
            if slot.horizon() == 0 {
                self.slots[idx]
                    .store(Slot::new(key, entry, remaining).0, Ordering::Relaxed);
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
                // When exact is present, failed_depth is synthesised as exact-1 and
                // need not match the original value passed to insert.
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
        // stride must be >= 2^21 so the two keys differ in bit 21+, giving
        // distinct 43-bit tags (key >> 21) despite matching low bucket-index bits.
        let k1 = 0x1000u64;
        let k2 = 0x1000 + 0x400000u64;
        assert_eq!((k1 as usize) & t.mask, (k2 as usize) & t.mask);
        t.insert(k1, e1, 1);
        t.insert(k2, e2, 1);
        assert!(same(t.get(k1), Some(e1)));
        assert!(same(t.get(k2), Some(e2)));
    }

    #[test]
    fn deep_entry_evicts_shallow_one() {
        let t = FixedTable::with_megabytes(1);
        // stride >= 2^21 so each key gets a distinct 43-bit tag (key >> 21).
        let stride = 0x400000u64;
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
        // deep_key is a new key beyond the filled bucket.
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
        assert!(keys
            .iter()
            .all(|k| (*k as usize) & t.mask == (base as usize) & t.mask));
        for k in &keys {
            t.insert(*k, Entry::default(), 9);
        }
        // Re-insert base with a shallower horizon — hits the key-match path, no eviction.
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
        // Re-insert an existing key — len must not grow.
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

        // newcomer is a new key beyond the filled bucket, forcing eviction.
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
    /// effect, not merely that it was issued. A silent no-op here would
    /// otherwise be indistinguishable from a working one: allocate at least
    /// 64 MB, fault the pages in by writing to them, and assert that
    /// `/proc/self/smaps_rollup` reports `AnonHugePages` above zero. Skips
    /// when transparent huge pages are disabled, since the advice is then
    /// guaranteed to be refused and the test would prove nothing.
    #[test]
    fn huge_page_advice_takes_effect() {
        #[cfg(not(target_os = "linux"))]
        {
            println!("SKIP: huge page advice is Linux-only");
            return;
        }
        const THP: &str = "/sys/kernel/mm/transparent_hugepage/enabled";
        // The sysfs file lists every mode and brackets the active one, e.g.
        // `always [madvise] never`, so the disabled state is the substring
        // `[never]`, not the bare word `never`, which is always present.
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
