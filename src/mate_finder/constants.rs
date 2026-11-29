/// Default maximum search depth in plies, used by `Position::default`.
pub const DEFAULT_MAX_PLY: usize = 3;

/// Hard upper bound on `max_ply` imposed by the transposition table layout.
///
/// Plies are stored in a 7-bit field (`horizon`, `failed_depth`, `exact` in
/// `Slot`), so a value above 127 would silently truncate a proven mate
/// distance. `Position::new` panics rather than allowing a silent wrong answer.
pub const MAX_TABLE_PLY: usize = 127;
