//! Tunables and limits for the CLI and UCI front ends.

use c4_e5_mate::mate_finder::constants::MAX_TABLE_PLY;
use std::time::Duration;

/// Stands in for "no depth limit" when a search is bounded by time instead.
/// Equal to `MAX_TABLE_PLY` (127), which is odd (required by `Position::new`),
/// unreachable in practice (a mate in 64 is far beyond any game position), and
/// is the maximum ply the transposition table can store (7-bit horizon field).
pub(crate) const UCI_TIME_BOUNDED_PLY: usize = MAX_TABLE_PLY;

/// A bare `go` should strictly search until `stop`, which cannot be honoured
/// while the loop is synchronous, so a default budget is applied instead —
/// hanging a GUI being the worse failure.
pub(crate) const UCI_DEFAULT_MOVETIME_MS: u64 = 10_000;

/// Minimum transposition table size in megabytes accepted from a GUI.
pub(crate) const HASH_MIN_MB: usize = 1;

/// Maximum transposition table size in megabytes accepted from a GUI. A
/// high ceiling is offered rather than recommended: resident memory
/// tracks the declared size, not the slots used, so over-sizing wastes
/// real memory before any useful work is done.
pub(crate) const HASH_MAX_MB: usize = 16384;

/// Maximum number of principal variations accepted from a GUI.
pub(crate) const MULTIPV_MAX: usize = 218;

/// Maximum thread count declared to a GUI. A fixed 1024 avoids a
/// machine-dependent maximum, which would make a GUI config non-portable;
/// oversubscription beyond the core count is the caller's choice.
pub(crate) const THREADS_MAX: usize = 1024;

/// Width of the indeterminate progress bar, in characters.
pub(crate) const BAR_WIDTH: usize = 30;

/// Width of the moving block within the indeterminate bar, in characters.
pub(crate) const BLOCK_WIDTH: usize = 4;

/// How often the repainter thread wakes to redraw the bar.
pub(crate) const REPAINT_INTERVAL: Duration = Duration::from_millis(200);

/// Minimum number of completed depths required before the bar switches from
/// the spinner layout to the depth-and-elapsed layout.
pub(crate) const MIN_FIT_POINTS: usize = 3;

/// Floor for the per-depth growth rate used to weight the bar. Expressed as
/// a factor per depth step: even when the measured growth looks mild, the
/// final depth is assumed to dominate, because on every position measured it
/// did. A factor of 8 gives the last depth roughly 88% of the bar.
pub(crate) const MIN_GROWTH_FACTOR: f64 = 8.0;

/// Ceiling, so one freak ratio cannot make every earlier depth round to zero
/// width.
pub(crate) const MAX_GROWTH_FACTOR: f64 = 64.0;
