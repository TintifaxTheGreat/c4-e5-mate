//! Tunables and limits for the search and its transposition table.

use std::time::Duration;

/// Default maximum search depth in plies, used by `Position::default`.
pub const DEFAULT_MAX_PLY: usize = 3;

/// Hard upper bound on `max_ply` imposed by the transposition table layout.
///
/// Plies are stored in a 7-bit field (`horizon`, `value` in `Slot`), so a
/// value above 127 would silently truncate a proven mate distance.
/// `Position::new` panics rather than allowing a silent wrong answer.
pub const MAX_TABLE_PLY: usize = 127;

/// Ply passed by callers outside the progress-reporting search, chosen so that
/// it can never fall inside the tracked range however deep the recursion goes,
/// and so that adding the search depth to it cannot overflow.
pub(crate) const UNTRACKED_PLY: usize = usize::MAX / 2;

/// How often the node counter is published for cross-thread readers. A power
/// of two so the check is a mask rather than a division. At a few million
/// nodes per second this publishes often enough to look continuous.
pub(crate) const NODE_PUBLISH_INTERVAL: u64 = 65_536;

/// Wall-clock budget for PV/root-move reconstruction after a mate distance
/// is proven but `stop` left gaps in the memo on the proof line.
///
/// Bounds the unbounded re-derivation so a GUI's `stop` cannot look like a
/// hang; see [`Position::unresolved_proof`] for the fallback.
pub(crate) const RECONSTRUCTION_BUDGET: Duration = Duration::from_millis(300);

/// Divisor applied to a defender reply's score when the reply sets up a check
/// for the next ply. A lower score is searched first, so the discount promotes
/// replies that constrain the attacker. Set to 1 to disable the term.
pub(crate) const DELAY_DISCOUNT: i32 = 2;

/// How many plies below the root report move-by-move progress. Two gives the
/// bar roughly a few hundred steps instead of a few dozen, which matters
/// because a single root move can hold most of a depth's work.
pub(crate) const PROGRESS_PLIES: usize = 2;

/// Horizon covered by the per-ply attacker-killer table that
/// [`Position::ordered_alpha_moves`] reorders moves with. A ply at or past
/// this bound simply gets no reordering; correctness never depends on it.
pub(crate) const MAX_KILLER_PLY: usize = 128;

/// Upper bound on legal moves in any position, used to size the
/// fixed-capacity stack buffers for attacker-killer ordering with no
/// per-node heap allocation. 218 is the true max; 256 leaves headroom.
pub(crate) const MAX_LEGAL_MOVES: usize = 256;

/// Minimum `remaining` depth before a node is worth splitting. Below this the
/// subtrees are too small to cover the rayon task overhead (~10 k node floor).
pub(crate) const SPLIT_MIN_REMAINING: usize = 7;

/// Number of remaining-horizon buckets `horizon_inserts` is indexed by.
pub(crate) const HORIZON_BUCKETS: usize = 64;

/// Machine-independent default table size in megabytes.
pub(crate) const DEFAULT_MEMO_MB: usize = 256;

/// Default when transparent huge pages are unavailable: without large
/// pages, first-touch page faults cost enough to make 256 MB slower, so
/// 128 MB is the conservative choice.
pub(crate) const DEFAULT_MEMO_MB_NO_THP: usize = 128;

/// Minimum table size; below this, recomputation cost rises steeply.
pub(crate) const DEFAULT_MEMO_FLOOR_MB: usize = 16;
