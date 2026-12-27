use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub(crate) const INF: u32 = (1 << 20) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DfpnEntry {
    pub(crate) pn: u32,
    pub(crate) dn: u32,
}

/// One DFPN slot packed into a single `u64`:
///
/// ```text
/// bits [63:40]  24-bit key tag   (high 24 bits of Zobrist hash: key >> 40)
/// bits [39:20]  20-bit pn        (proof number, 0..=INF)
/// bits [19:0]   20-bit dn        (disproof number, 0..=INF)
/// ```
///
/// `pn == 0 && dn == 0` is the empty sentinel. It is never a valid DFPN
/// state: proved nodes have pn=0,dn=INF and disproved nodes have pn=INF,dn=0,
/// so the zero word is unambiguously empty without an initialisation pass.
#[derive(Clone, Copy, Default)]
#[repr(transparent)]
struct DfpnSlot(u64);

const KEY_SHIFT: u32 = 40;
const PN_SHIFT: u32 = 20;
const FIELD_MASK: u64 = (1 << 20) - 1;

impl DfpnSlot {
    fn new(key: u64, entry: DfpnEntry) -> Self {
        let tag = key >> KEY_SHIFT;
        let pn = (entry.pn.min(INF) as u64) << PN_SHIFT;
        let dn = entry.dn.min(INF) as u64;
        DfpnSlot((tag << KEY_SHIFT) | pn | dn)
    }

    fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn matches_key(self, key: u64) -> bool {
        self.0 >> KEY_SHIFT == key >> KEY_SHIFT
    }

    fn entry(self) -> DfpnEntry {
        DfpnEntry {
            pn: ((self.0 >> PN_SHIFT) & FIELD_MASK) as u32,
            dn: (self.0 & FIELD_MASK) as u32,
        }
    }

    fn max_pn_dn(self) -> u32 {
        let pn = ((self.0 >> PN_SHIFT) & FIELD_MASK) as u32;
        let dn = (self.0 & FIELD_MASK) as u32;
        pn.max(dn)
    }
}

const SLOTS_PER_BUCKET: usize = 8;
const MIN_BUCKETS: usize = 4;
const BYTES_PER_BUCKET: usize = SLOTS_PER_BUCKET * std::mem::size_of::<AtomicU64>();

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

/// Default DFPN table size: 64 MB, capped at 20% of available memory,
/// floor of 4 MB.
pub(crate) fn default_dfpn_mb() -> usize {
    let base = 64usize;
    let chosen = match available_memory_mb() {
        Some(avail) => base.min(avail / 5),
        None => base,
    };
    chosen.max(4)
}

/// A fixed-size DFPN transposition table with 8-way bucketed slots. Each
/// slot stores a 24-bit key tag plus 20-bit proof and disproof numbers. A
/// full bucket evicts the entry with the smallest `max(pn, dn)` — the one
/// closest to resolution and cheapest to re-derive.
pub(crate) struct DfpnTable {
    slots: Vec<AtomicU64>,
    mask: usize,
    len: AtomicUsize,
}

impl DfpnTable {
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

    pub(crate) fn get(&self, key: u64) -> Option<DfpnEntry> {
        let bucket = (key as usize) & self.mask;
        let base = bucket * SLOTS_PER_BUCKET;
        for i in 0..SLOTS_PER_BUCKET {
            let slot = DfpnSlot(self.slots[base + i].load(Ordering::Relaxed));
            if !slot.is_empty() && slot.matches_key(key) {
                return Some(slot.entry());
            }
        }
        None
    }

    pub(crate) fn insert(&self, key: u64, entry: DfpnEntry) {
        let bucket = (key as usize) & self.mask;
        let base = bucket * SLOTS_PER_BUCKET;

        for i in 0..SLOTS_PER_BUCKET {
            let idx = base + i;
            let slot = DfpnSlot(self.slots[idx].load(Ordering::Relaxed));
            if !slot.is_empty() && slot.matches_key(key) {
                self.slots[idx].store(DfpnSlot::new(key, entry).0, Ordering::Relaxed);
                return;
            }
        }

        for i in 0..SLOTS_PER_BUCKET {
            let idx = base + i;
            let slot = DfpnSlot(self.slots[idx].load(Ordering::Relaxed));
            if slot.is_empty() {
                self.slots[idx].store(DfpnSlot::new(key, entry).0, Ordering::Relaxed);
                self.len.fetch_add(1, Ordering::Relaxed);
                return;
            }
        }

        let mut victim = base;
        for i in 1..SLOTS_PER_BUCKET {
            let idx = base + i;
            let s = DfpnSlot(self.slots[idx].load(Ordering::Relaxed));
            if s.max_pn_dn()
                < DfpnSlot(self.slots[victim].load(Ordering::Relaxed)).max_pn_dn()
            {
                victim = idx;
            }
        }
        self.slots[victim].store(DfpnSlot::new(key, entry).0, Ordering::Relaxed);
    }

    pub(crate) fn len(&self) -> usize {
        self.len.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // For a 1 MB table: 1_048_576 / 64 = 16_384 buckets, mask = 0x3FFF.
    // Stride = 1 << 40 is a multiple of 2^14 (same bucket index) and
    // increases key >> 40 by 1 per step (distinct tags).
    const COLLISION_STRIDE: u64 = 1u64 << 40;
    const COLLISION_BASE: u64 = 0x1000;

    fn colliding_key(i: usize) -> u64 {
        COLLISION_BASE + i as u64 * COLLISION_STRIDE
    }

    #[test]
    fn slot_is_8_bytes() {
        assert_eq!(std::mem::size_of::<DfpnSlot>(), 8);
    }

    #[test]
    fn insert_then_get_returns_same_entry() {
        let t = DfpnTable::with_megabytes(1);
        let entry = DfpnEntry { pn: 3, dn: 7 };
        t.insert(0xdeadbeef, entry);
        assert_eq!(t.get(0xdeadbeef), Some(entry));
    }

    #[test]
    fn never_inserted_key_returns_none() {
        let t = DfpnTable::with_megabytes(1);
        assert_eq!(t.get(0x1234), None);
    }

    #[test]
    fn colliding_keys_both_retrievable() {
        let t = DfpnTable::with_megabytes(1);
        let k1 = colliding_key(0);
        let k2 = colliding_key(1);
        assert_eq!((k1 as usize) & t.mask, (k2 as usize) & t.mask);
        assert_ne!(k1 >> 40, k2 >> 40);
        let e1 = DfpnEntry { pn: 1, dn: 10 };
        let e2 = DfpnEntry { pn: 2, dn: 20 };
        t.insert(k1, e1);
        t.insert(k2, e2);
        assert_eq!(t.get(k1), Some(e1));
        assert_eq!(t.get(k2), Some(e2));
    }

    #[test]
    fn full_bucket_evicts_most_resolved() {
        let t = DfpnTable::with_megabytes(1);
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET).map(colliding_key).collect();
        assert!(keys
            .iter()
            .all(|k| (*k as usize) & t.mask == (COLLISION_BASE as usize) & t.mask));

        // Fill 7 slots with high max(pn,dn)=100, one slot with max=1.
        for k in &keys[..SLOTS_PER_BUCKET - 1] {
            t.insert(*k, DfpnEntry { pn: 100, dn: 100 });
        }
        let victim_key = keys[SLOTS_PER_BUCKET - 1];
        t.insert(victim_key, DfpnEntry { pn: 1, dn: 1 });

        // The 9th key triggers eviction; victim_key has smallest max(pn,dn).
        let newcomer = colliding_key(SLOTS_PER_BUCKET);
        t.insert(newcomer, DfpnEntry { pn: 50, dn: 50 });

        assert_eq!(t.get(newcomer), Some(DfpnEntry { pn: 50, dn: 50 }));
        assert_eq!(t.get(victim_key), None, "most-resolved slot must be evicted");
        for k in &keys[..SLOTS_PER_BUCKET - 1] {
            assert_eq!(t.get(*k), Some(DfpnEntry { pn: 100, dn: 100 }));
        }
    }

    #[test]
    fn reinserting_existing_key_updates_in_place() {
        let t = DfpnTable::with_megabytes(1);
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET).map(colliding_key).collect();
        for k in &keys {
            t.insert(*k, DfpnEntry { pn: 5, dn: 5 });
        }
        // Bucket is full; re-insert an existing key — must update, not evict.
        let updated = DfpnEntry { pn: 2, dn: 9 };
        t.insert(keys[3], updated);
        assert_eq!(t.get(keys[3]), Some(updated));
        // All other keys must still be present.
        for k in keys.iter().filter(|&&k| k != keys[3]) {
            assert_eq!(t.get(*k), Some(DfpnEntry { pn: 5, dn: 5 }));
        }
    }

    #[test]
    fn len_tracks_distinct_live_keys() {
        let t = DfpnTable::with_megabytes(1);
        assert_eq!(t.len(), 0);
        let keys: Vec<u64> = (0..SLOTS_PER_BUCKET).map(colliding_key).collect();
        for k in &keys {
            t.insert(*k, DfpnEntry { pn: 10, dn: 10 });
        }
        assert_eq!(t.len(), SLOTS_PER_BUCKET);
        // Re-insert existing key: no new empty slot consumed.
        t.insert(keys[0], DfpnEntry { pn: 3, dn: 3 });
        assert_eq!(t.len(), SLOTS_PER_BUCKET);
        // Insert 9th key (eviction): still no new empty slot consumed.
        t.insert(colliding_key(SLOTS_PER_BUCKET), DfpnEntry { pn: 50, dn: 50 });
        assert_eq!(t.len(), SLOTS_PER_BUCKET);
    }

    #[test]
    fn key_zero_is_retrievable() {
        let t = DfpnTable::with_megabytes(1);
        assert_eq!(t.get(0), None);
        // pn=0 dn=INF is a proved node; must not be confused with the empty sentinel.
        let entry = DfpnEntry { pn: 0, dn: INF };
        t.insert(0, entry);
        assert_eq!(t.get(0), Some(entry));
    }

    #[test]
    fn inf_values_clamp_correctly() {
        let t = DfpnTable::with_megabytes(1);
        t.insert(0xaaaa, DfpnEntry { pn: INF + 1, dn: 0 });
        assert_eq!(t.get(0xaaaa), Some(DfpnEntry { pn: INF, dn: 0 }));
        t.insert(0xbbbb, DfpnEntry { pn: 0, dn: u32::MAX });
        assert_eq!(t.get(0xbbbb), Some(DfpnEntry { pn: 0, dn: INF }));
    }
}
