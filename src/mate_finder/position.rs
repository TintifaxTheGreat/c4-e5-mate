use super::checks::check_masks;
#[cfg(debug_assertions)]
use super::checks::validate_check_gen;
use super::constants::*;
use super::memo::{Entry, FixedTable, Memo};
use cozy_chess::{
    get_bishop_moves, get_king_moves, get_knight_moves, get_pawn_attacks, get_rook_moves, BitBoard,
    Board, Color, GameStatus, Move, Piece, Rank, Square,
};
use std::cell::Cell;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HORIZON_BUCKETS: usize = 64;

/// Ply passed by callers outside the progress-reporting search, chosen so that
/// it can never fall inside the tracked range however deep the recursion goes,
/// and so that adding the search depth to it cannot overflow.
pub(crate) const UNTRACKED_PLY: usize = usize::MAX / 2;

/// How often the node counter is published for cross-thread readers. A power
/// of two so the check is a mask rather than a division. At a few million
/// nodes per second this publishes often enough to look continuous.
const NODE_PUBLISH_INTERVAL: u64 = 65_536;

/// Wall-clock budget given to PV/root-move reconstruction after a mate
/// distance has already been proven but `stop` (or an expired search
/// deadline) left the memo with gaps on the proof line.
///
/// Reconstruction re-derives a missing entry with a fresh, unbounded
/// sub-search, and that cost is not small: measured on the engine's own
/// `go mate 8` repro FEN with a `stop` landing mid-reconstruction, a 256 MB
/// table (the UCI default) reconstructs in 22 ms, but a 1/4/16 MB table —
/// with more eviction churn, non-monotonically with size — took 4.5 s,
/// 25.1 s and 8.1 s respectively. A UCI GUI waiting on `bestmove` after
/// `stop` will read any of those last three as a hung engine. 300 ms keeps
/// over an order of magnitude of headroom above the default-table case while
/// being short enough that the small-table cases still fall back promptly
/// instead of hanging; there is no dial that makes every table size finish
/// inside a "prompt" budget, so this gives up completeness in that case
/// (see [`Position::unresolved_proof`]) rather than correctness or liveness.
const RECONSTRUCTION_BUDGET: Duration = Duration::from_millis(300);

/// Divisor applied to a defender reply's score when the reply sets up a check
/// for the next ply. A lower score is searched first, so the discount promotes
/// replies that constrain the attacker. Set to 1 to disable the term.
const DELAY_DISCOUNT: i32 = 2;

/// How many plies below the root report move-by-move progress. Two gives the
/// bar roughly a few hundred steps instead of a few dozen, which matters
/// because a single root move can hold most of a depth's work.
const PROGRESS_PLIES: usize = 2;

/// Horizon covered by the per-ply attacker-killer table that
/// [`Position::ordered_alpha_moves`] reorders alpha nodes' moves with.
///
/// Deliberately independent of `PROGRESS_PLIES` (2), which exists only for the
/// progress bar. 128 covers `MAX_TABLE_PLY`. A ply at or past this bound
/// simply gets no killer reordering: [`Position::ordered_alpha_moves`] and
/// [`Position::record_killer`] both fall back to a no-op past it, so search
/// correctness never depends on this bound, only on how much of the tree
/// benefits from the reordering.
const MAX_KILLER_PLY: usize = 128;

/// Upper bound on legal moves in any position, used to size the fixed-capacity
/// stack buffers the sequential alpha branch uses to apply attacker-killer
/// move ordering without a per-node heap allocation. A legal chess position
/// has at most 218 legal moves, so 256 leaves headroom without meaningfully
/// growing the stack frame.
const MAX_LEGAL_MOVES: usize = 256;

/// Filler value for the unused tail of a fixed-capacity move buffer sized to
/// [`MAX_LEGAL_MOVES`]. `from == to` so it can never equal a real move.
const KILLER_SENTINEL: Move = Move {
    from: Square::A1,
    to: Square::A1,
    promotion: None,
};

/// Minimum `remaining` depth before a node is worth splitting. Below this the
/// subtrees are too small to cover the rayon task overhead (~10 k node floor).
const SPLIT_MIN_REMAINING: usize = 7;

/// Progress reported by the iterative-deepening driver.
pub enum ProgressEvent {
    /// Emitted before the search at `depth` begins.
    DepthStarted { depth: usize, max_ply: usize },
    /// Emitted after the search at `depth` completes, with its wall-clock duration.
    DepthFinished { depth: usize, elapsed: Duration },
}

/// A snapshot of the search counters.
///
/// `Position` keeps the live counters in `Cell`s so `eval_node` can update them
/// through `&self`; this read-only view is what callers see.
#[derive(Clone, Copy, Debug)]
pub struct SearchStats {
    /// Nodes entered, including the root.
    pub nodes: u64,
    /// Memo lookups attempted.
    pub probes: u64,
    /// Lookups answered by a stored exact distance.
    pub exact_hits: u64,
    /// Lookups answered by a stored failure bound.
    pub failed_hits: u64,
    /// Lookups that found nothing usable.
    pub misses: u64,
    /// Entries inserted into the memo.
    pub inserts: u64,
    /// Largest number of live memo entries seen.
    ///
    /// With `--threads N > 1` this is approximate: each worker tracks the table
    /// size independently and the per-worker peaks are merged by taking the
    /// maximum. The true peak may be higher than any single worker observed.
    pub peak_entries: u64,
    /// Inserts per remaining-horizon value; sums to `inserts`.
    pub horizon_inserts: [u64; HORIZON_BUCKETS],
    /// The transposition table budget in megabytes actually in use for this
    /// search: the value passed to `--memo-mb`, or the auto-chosen default.
    pub table_mb: usize,
    /// Peak resident set size of the process in megabytes, as recorded by the
    /// kernel. This is the high-water mark, not the current value.
    pub peak_rss_mb: usize,
}

/// Last two mate-achieving attacker moves per ply, maintained by
/// [`Position::record_killer`] and consulted by
/// [`Position::ordered_alpha_moves`] to reorder each alpha node's move list.
#[derive(Clone, Copy)]
struct KillerTable {
    first: [Option<Move>; MAX_KILLER_PLY],
    second: [Option<Move>; MAX_KILLER_PLY],
}

impl KillerTable {
    /// Returns an empty table.
    fn new() -> Self {
        Self {
            first: [None; MAX_KILLER_PLY],
            second: [None; MAX_KILLER_PLY],
        }
    }
}

/// Builds one fresh, per-ply set of move buffers for [`Position::move_bufs`].
/// Only ever called from [`Position::with_board`] and
/// [`Position::worker_clone`], never per node, so the one-time cost of
/// filling [`MAX_KILLER_PLY`] buffers with [`KILLER_SENTINEL`] is paid once
/// per search (or per worker), not once per alpha node.
fn new_move_bufs() -> Box<[std::cell::RefCell<[Move; MAX_LEGAL_MOVES]>]> {
    (0..MAX_KILLER_PLY)
        .map(|_| std::cell::RefCell::new([KILLER_SENTINEL; MAX_LEGAL_MOVES]))
        .collect()
}

/// A chess position together with a search depth.
///
/// `max_ply` is the maximum number of plies to search for a forced mate and is
/// counted in plies, so it is always odd.
pub struct Position {
    /// Maximum search depth in plies; always odd.
    pub max_ply: usize,
    /// The position being solved.
    pub board: Board,
    probes: Cell<u64>,
    exact_hits: Cell<u64>,
    failed_hits: Cell<u64>,
    misses: Cell<u64>,
    inserts: Cell<u64>,
    nodes: Cell<u64>,
    /// Mirrors the `nodes` counter for readers on other threads. Published
    /// every `NODE_PUBLISH_INTERVAL` nodes rather than on every node, because
    /// an atomic read-modify-write in the hot path would cost real time at
    /// the scale of this search. The value therefore lags the true count by
    /// at most the publish interval, and is exact at each depth boundary.
    published_nodes: Arc<AtomicU64>,
    /// Moves finished and moves in total, per tracked ply. The only bounded
    /// progress measure the search has: a move list's length is known once
    /// generated, while the cost of any single move is not.
    published_done: [Arc<AtomicU64>; PROGRESS_PLIES],
    published_total: [Arc<AtomicU64>; PROGRESS_PLIES],
    peak_entries: Cell<u64>,
    horizon_inserts: [Cell<u64>; HORIZON_BUCKETS],
    /// Last two mate-achieving attacker moves per ply. Maintained by
    /// [`Position::record_killer`] and consulted by
    /// [`Position::ordered_alpha_moves`] to reorder each alpha node's move
    /// list (newest first). Each worker clone gets its own table (see
    /// [`Position::worker_clone`]), so this needs no shared mutable state.
    killers: std::cell::RefCell<KillerTable>,
    /// One fixed-capacity move buffer per ply below [`MAX_KILLER_PLY`], used
    /// by [`Position::ordered_alpha_moves`] so the sequential alpha branch
    /// never initialises a move buffer on the per-node hot path: each buffer
    /// is filled, sized once per [`Position`] (or worker clone), and reused
    /// node after node.
    ///
    /// One buffer per ply rather than one shared buffer, because the search
    /// recurses: a node at ply `p` keeps its buffer borrowed for the whole of
    /// its move loop, including while it recurses into ply `p + 1`, which
    /// borrows a different buffer. A single shared buffer would make that
    /// recursive borrow conflict with the outer one.
    move_bufs: Box<[std::cell::RefCell<[Move; MAX_LEGAL_MOVES]>]>,
    memo_mb: Option<usize>,
    /// When true, only checking moves by the mating side are considered, so
    /// the reported distance is the shortest all-checks mate.
    pub(crate) forced: bool,
    /// Wall time spent in each root move during the last depth searched,
    /// recorded only when [`Position::profile_root`] is set.
    root_profile: std::cell::RefCell<Vec<(Move, Duration)>>,
    /// Whether to record per-root-move wall times. Off by default; the timing
    /// calls sit in the move loop at ply 0 only, so the overhead is a few
    /// dozen `Instant::now` calls per depth.
    profile_root: bool,
    /// Number of threads used to evaluate root moves in `best_moves`.
    /// 1 (the default) is the canonical, deterministic, byte-identical path.
    threads: usize,
    /// Cleared to stop the search. Shared so an external `stop` can clear it
    /// from another thread. Always present so the hot-path check is a single
    /// relaxed load with no `Option` branch.
    running: Arc<AtomicBool>,
    /// Wall-clock deadline, checked only at node-publish boundaries, so a
    /// budget costs one clock read per `NODE_PUBLISH_INTERVAL` nodes rather
    /// than a thread.
    deadline: Option<Instant>,
    /// Set when a node actually returned early because the search was stopped.
    /// Distinct from `running` being false: a deadline that expires after the
    /// search has already finished truncates nothing.
    aborted: Cell<bool>,
    /// Wall-clock deadline for PV/root-move reconstruction, set by
    /// [`Position::resume_for_reconstruction`] and checked in place of
    /// `deadline` once reconstruction is under way. See that method and
    /// [`RECONSTRUCTION_BUDGET`] for why reconstruction needs its own bound
    /// rather than reusing `deadline` or running unbounded.
    reconstruction_deadline: Cell<Option<Instant>>,
    /// Set by [`Position::principal_variation_impl`] and
    /// [`Position::best_moves_with_progress`] when a mate distance was
    /// proven but [`RECONSTRUCTION_BUDGET`] ran out before a line could be
    /// recovered from it, so a caller that only sees `None`/an empty move
    /// list back can still report the distance it does know.
    unresolved_proof: Cell<Option<usize>>,
}

impl Position {
    /// Create a position from a FEN string and a maximum search depth in plies.
    ///
    /// # Panics
    ///
    /// Panics if `max_ply` is even, exceeds `MAX_TABLE_PLY` (127), or if `fen`
    /// does not parse as a valid FEN.
    pub fn new(fen: String, max_ply: usize) -> Self {
        assert!(max_ply % 2 == 1, "Max ply must be odd");
        match Board::from_str(&fen) {
            Ok(board) => Self::with_board(board, max_ply),
            Err(_) => panic!("FEN not valid"),
        }
    }

    /// Builds a position around an already parsed board.
    ///
    /// This is the single initialiser list shared by [`Position::new`] and
    /// `Default`, so a new field cannot be added to one and forgotten in the
    /// other.
    ///
    /// # Panics
    ///
    /// Panics if `max_ply` exceeds `MAX_TABLE_PLY`, because the transposition
    /// table stores plies in 7-bit fields and a larger value would silently
    /// truncate a proven mate distance into a wrong answer.
    fn with_board(board: Board, max_ply: usize) -> Self {
        assert!(
            max_ply <= MAX_TABLE_PLY,
            "max_ply {max_ply} exceeds MAX_TABLE_PLY {MAX_TABLE_PLY}; \
             plies are stored in 7-bit table fields"
        );
        Self {
            max_ply,
            published_done: std::array::from_fn(|_| Arc::new(AtomicU64::new(0))),
            published_total: std::array::from_fn(|_| Arc::new(AtomicU64::new(0))),
            board,
            probes: Cell::new(0),
            exact_hits: Cell::new(0),
            failed_hits: Cell::new(0),
            misses: Cell::new(0),
            inserts: Cell::new(0),
            nodes: Cell::new(0),
            published_nodes: Arc::new(AtomicU64::new(0)),
            peak_entries: Cell::new(0),
            horizon_inserts: [const { Cell::new(0) }; HORIZON_BUCKETS],
            killers: std::cell::RefCell::new(KillerTable::new()),
            move_bufs: new_move_bufs(),
            memo_mb: None,
            forced: false,
            root_profile: std::cell::RefCell::new(Vec::new()),
            profile_root: false,
            threads: 1,
            running: Arc::new(AtomicBool::new(true)),
            deadline: None,
            aborted: Cell::new(false),
            reconstruction_deadline: Cell::new(None),
            unresolved_proof: Cell::new(None),
        }
    }

    /// Sets the transposition table to a fixed-size table of `mb` megabytes.
    ///
    /// The table is allocated once and never grows; when a bucket is full the
    /// shallowest entry is evicted. Omitting this uses a default-sized table
    /// based on available memory.
    pub fn with_memo_mb(mut self, mb: usize) -> Self {
        self.memo_mb = Some(mb);
        self
    }

    /// Restricts the search to all-checks mates: every move played by the
    /// mating side must be a check, while the defender remains free to play
    /// any legal move.
    ///
    /// When an all-checks mate exists, the result is the shortest such mate
    /// and is at least as long as the ordinary forced-mate distance; when no
    /// such mate exists, the result is `None`. A position whose optimal mate
    /// needs a quiet move by the mating side falls into the latter case. The
    /// memo holds only forced distances, so a `Position` in this mode must not
    /// share its table with one in the other.
    pub fn with_forced(mut self) -> Self {
        self.forced = true;
        self
    }

    /// Shares an external stop flag. Clearing it stops the search.
    pub fn with_stop_flag(mut self, flag: Arc<AtomicBool>) -> Self {
        self.running = flag;
        self
    }

    /// Stops the search once `budget` has elapsed.
    pub fn with_time_budget(mut self, budget: Duration) -> Self {
        self.deadline = Some(Instant::now() + budget);
        self
    }

    /// True when the search ended because it was stopped rather than because
    /// the horizon was exhausted. A truncated search proves nothing about the
    /// absence of a mate; it may still have proven one at a completed depth.
    pub fn was_truncated(&self) -> bool {
        self.aborted.get()
    }

    /// Re-arms the shared stop flag after a search that was genuinely
    /// stopped externally has nonetheless proven a mate distance, so that PV
    /// and root-move reconstruction can re-derive any memo entry the search
    /// evicted along the way, under a fresh [`RECONSTRUCTION_BUDGET`] clock
    /// that bounds how long that is allowed to take.
    ///
    /// A no-op unless [`Position::was_truncated`] is already true. A search
    /// that ran to completion never touched `running`, so it already has
    /// the unbounded re-derivation fallback a non-aborted search has always
    /// had (a cache miss just calls `eval_node` fresh); arming a budget on
    /// top of that would do nothing but impose an artificial cutoff on
    /// ordinary enumeration that happens to run long, which is a real
    /// regression this method caused once and must not cause again: calling
    /// it unconditionally made `best_moves_with_progress`'s root-move
    /// enumeration — the CLI's default `best` output and UCI's `MultiPV`
    /// path — report a false truncation on any position whose enumeration
    /// alone exceeded 300 ms, because the budget expired mid-enumeration and
    /// the next `eval_node` call set `aborted` from a `running` that this
    /// method itself, not an external `stop`, had turned off.
    ///
    /// A `stop` (or an expired deadline) that fires while the search is
    /// examining an unrelated sibling does not undo an already-confirmed
    /// proof: everything the proof depended on was inserted into the memo
    /// before the flag went false. But the same flag going false also blocks
    /// every *subsequent* `eval_node` call, including the read-only replay
    /// reconstruction performs to recover an entry the memo's horizon-based
    /// eviction has since overwritten.
    ///
    /// The re-derivation this unlocks is a fresh, unbounded sub-search, so it
    /// needs its own bound rather than inheriting `deadline`: `deadline` is
    /// often already long past — that is why reconstruction is needed at
    /// all — and letting a past deadline govern reconstruction would make it
    /// fail before doing any work. `reconstruction_deadline` takes priority
    /// over `deadline` in [`Position::eval_node`] for exactly this reason,
    /// and callers must clear it with
    /// [`Position::stop_reconstruction`] once reconstruction ends so it
    /// cannot outlive the call that armed it.
    fn resume_for_reconstruction(&self) {
        if !self.aborted.get() {
            return;
        }
        self.running.store(true, Ordering::Relaxed);
        self.reconstruction_deadline
            .set(Some(Instant::now() + RECONSTRUCTION_BUDGET));
    }

    /// Clears the reconstruction budget armed by
    /// [`Position::resume_for_reconstruction`], so a deadline scoped to one
    /// reconstruction attempt cannot govern anything that runs on this
    /// `Position` afterwards (another `eval_node` call made directly, or a
    /// later reconstruction attempt that should get its own fresh budget).
    /// A no-op if no budget was armed.
    fn stop_reconstruction(&self) {
        self.reconstruction_deadline.set(None);
    }

    /// The mate distance proven by the most recent search, when the line
    /// achieving it could not be recovered inside [`RECONSTRUCTION_BUDGET`].
    ///
    /// `None` in every other case: no search has run, the search found no
    /// mate, or reconstruction succeeded and the real answer already carries
    /// the distance. Exists so a caller that only sees `None` (from
    /// [`Position::principal_variation`]) or an empty move list (from
    /// [`Position::best_moves`]) can still report that a mate *was* proven,
    /// rather than looking indistinguishable from "no forced mate at all".
    pub fn unresolved_proof(&self) -> Option<usize> {
        self.unresolved_proof.get()
    }

    /// Sets the number of threads used to evaluate root moves in `best_moves`.
    ///
    /// `1` (the default) is the canonical deterministic mode: behaviour and
    /// node counts are byte-identical to the pre-threading baseline, and all
    /// committed benchmarks run at `--threads 1`. Values above 1 parallelise
    /// the root-move evaluation loop using Rayon work-stealing; the search
    /// itself (the iterative-deepening inside each root move) remains sequential.
    ///
    /// `n` is clamped to 1 on the low side by the caller; there is no internal
    /// upper bound, but Rayon will not use more threads than its global pool.
    pub fn with_threads(mut self, n: usize) -> Self {
        self.threads = n.max(1);
        self
    }

    /// Enables per-root-move timing, readable afterwards with [`Position::root_profile`].
    pub fn with_profile_root(mut self) -> Self {
        self.profile_root = true;
        self
    }

    /// The per-root-move wall times recorded for the last depth searched, in
    /// generation order. Empty unless profiling was enabled.
    pub fn root_profile(&self) -> Vec<(Move, Duration)> {
        self.root_profile.borrow().clone()
    }

    /// Returns the memo to use for a search, falling back to a default-sized
    /// fixed table when no size has been configured.
    pub(crate) fn memo_for(&self) -> FixedTable {
        match self.memo_mb {
            Some(mb) => FixedTable::with_megabytes(mb),
            None => FixedTable::default(),
        }
    }

    /// Returns a snapshot of the search counters.
    ///
    /// The live counters are `Cell`s so `eval_node` can update them through
    /// `&self`; this copies them into one plain value for reporting.
    pub fn stats(&self) -> SearchStats {
        let mut horizon_inserts = [0u64; HORIZON_BUCKETS];
        for (i, cell) in self.horizon_inserts.iter().enumerate() {
            horizon_inserts[i] = cell.get();
        }
        SearchStats {
            nodes: self.nodes.get(),
            probes: self.probes.get(),
            exact_hits: self.exact_hits.get(),
            failed_hits: self.failed_hits.get(),
            misses: self.misses.get(),
            inserts: self.inserts.get(),
            peak_entries: self.peak_entries.get(),
            horizon_inserts,
            table_mb: self
                .memo_mb
                .unwrap_or_else(crate::mate_finder::memo::default_memo_mb),
            peak_rss_mb: peak_rss_mb(),
        }
    }

    /// Promotes `mv` to the front of the per-ply attacker-killer table for
    /// `ply`, demoting the previous front entry to the second slot. A no-op
    /// if `mv` is already the front entry, or if `ply` falls outside the
    /// table's reach (as with [`UNTRACKED_PLY`]).
    ///
    /// Called for every alpha node that proves a mate distance: this is what
    /// drives the move ordering applied in
    /// [`Position::ordered_alpha_moves`].
    fn record_killer(&self, ply: usize, mv: Move) {
        if ply >= MAX_KILLER_PLY {
            return;
        }
        let mut killers = self.killers.borrow_mut();
        if killers.first[ply] != Some(mv) {
            killers.second[ply] = killers.first[ply];
            killers.first[ply] = Some(mv);
        }
    }

    /// Creates a worker copy of this `Position` for use in one search task.
    ///
    /// The worker shares all `Arc` fields (`running`, `published_nodes`,
    /// `published_done`, `published_total`) so it respects the global stop flag
    /// and contributes to the progress bar. All `Cell` counters start at zero so
    /// they can be summed across workers after the task finishes.
    pub(crate) fn worker_clone(&self) -> Self {
        Self {
            max_ply: self.max_ply,
            board: self.board.clone(),
            probes: Cell::new(0),
            exact_hits: Cell::new(0),
            failed_hits: Cell::new(0),
            misses: Cell::new(0),
            inserts: Cell::new(0),
            nodes: Cell::new(0),
            published_nodes: Arc::clone(&self.published_nodes),
            published_done: self.published_done.each_ref().map(Arc::clone),
            published_total: self.published_total.each_ref().map(Arc::clone),
            peak_entries: Cell::new(0),
            horizon_inserts: [const { Cell::new(0) }; HORIZON_BUCKETS],
            killers: std::cell::RefCell::new(KillerTable::new()),
            move_bufs: new_move_bufs(),
            memo_mb: self.memo_mb,
            forced: self.forced,
            root_profile: std::cell::RefCell::new(Vec::new()),
            profile_root: self.profile_root,
            threads: 1,
            running: Arc::clone(&self.running),
            deadline: self.deadline,
            aborted: Cell::new(false),
            reconstruction_deadline: Cell::new(self.reconstruction_deadline.get()),
            unresolved_proof: Cell::new(None),
        }
    }

    /// Adds all counter fields from `other` into `self`.
    ///
    /// `peak_entries` is a global property of the shared table; with multiple
    /// workers it is approximate (each worker sees only the entries it inserted
    /// and the ones already there at start). The merge takes the maximum rather
    /// than summing, which is the least-wrong single value.
    pub(crate) fn absorb_stats(&self, other: &Position) {
        self.nodes.set(self.nodes.get() + other.nodes.get());
        self.probes.set(self.probes.get() + other.probes.get());
        self.exact_hits
            .set(self.exact_hits.get() + other.exact_hits.get());
        self.failed_hits
            .set(self.failed_hits.get() + other.failed_hits.get());
        self.misses.set(self.misses.get() + other.misses.get());
        self.inserts.set(self.inserts.get() + other.inserts.get());
        let op = other.peak_entries.get();
        if op > self.peak_entries.get() {
            self.peak_entries.set(op);
        }
        for (mine, theirs) in self
            .horizon_inserts
            .iter()
            .zip(other.horizon_inserts.iter())
        {
            mine.set(mine.get() + theirs.get());
        }
        if other.aborted.get() {
            self.aborted.set(true);
        }
    }

    /// Visits every legal move for the side to move, checks first.
    ///
    /// When `remaining == 1` or `forced` is set the visit is restricted to the
    /// check superset, because only a check can complete a mate at the final
    /// ply and `forced` mode allows no quiet moves at all. Otherwise the visit
    /// is a full enumeration in three ordered tiers: pieces whose source is in
    /// `masks.sources` first, then pieces outside `sources` whose destination
    /// is in `masks.dests`, then the rest. A superset is acceptable for
    /// ordering because nothing is excluded, so the soundness argument that
    /// makes a superset mandatory for filtering does not apply here.
    ///
    /// Two further tiers have been tried and rejected on measurement: captures
    /// between the checks and the remainder (−0.10% nodes) and flight-square
    /// coverage (~0%, and 2.16% *worse* at 13 plies). Both reorder only the
    /// non-checking moves, and that residue is where mates are not. See
    /// `plans/move-ordering.md` before proposing a fourth tier.
    ///
    /// Every legal move is emitted exactly once: pieces in `sources` are
    /// consumed by pass 1 and excluded from the rest, while the other pieces
    /// have their destinations partitioned two ways — `dests`, then `!dests`.
    /// Those are disjoint and their union is everything.
    fn for_each_alpha_move(&self, board: &Board, remaining: usize, mut f: impl FnMut(Move)) {
        let masks = check_masks(board);
        if remaining == 1 || self.forced {
            #[cfg(debug_assertions)]
            validate_check_gen(board);
            board.generate_moves_for(masks.sources, |moves| {
                for mv in moves {
                    f(mv);
                }
                false
            });
            board.generate_moves_for(!masks.sources, |mut moves| {
                moves.to &= masks.dests;
                for mv in moves {
                    f(mv);
                }
                false
            });
        } else {
            board.generate_moves_for(masks.sources, |moves| {
                for mv in moves {
                    f(mv);
                }
                false
            });
            board.generate_moves_for(!masks.sources, |mut moves| {
                moves.to &= masks.dests;
                for mv in moves {
                    f(mv);
                }
                false
            });
            board.generate_moves_for(!masks.sources, |mut moves| {
                moves.to &= !masks.dests;
                for mv in moves {
                    f(mv);
                }
                false
            });
        }
    }

    /// Fills `out` with this alpha node's legal moves, stably partitioned so
    /// that the per-ply attacker-killer table's entries (if present and
    /// actually legal here) come first, followed by every other move in its
    /// original [`Position::for_each_alpha_move`] order. Returns the number
    /// of moves written.
    ///
    /// This is the lowest-risk shape for applying the killer table: moves are
    /// generated exactly as before and only reordered afterwards, so every
    /// legality and check-generation guarantee `for_each_alpha_move` already
    /// provides carries over unchanged, and a killer move that happens to be
    /// illegal in the current position (common, since it was learned at a
    /// different sibling node) is simply never promoted.
    ///
    /// The reorder is done in place with `rotate_right`, which promotes the
    /// found element to the front of a sub-slice while preserving the
    /// relative order of everything it displaces — i.e. a stable partition —
    /// without a second buffer to partition into. `out` must have at least
    /// [`MAX_LEGAL_MOVES`] capacity, which always suffices since a legal
    /// chess position has at most 218 legal moves; its incoming contents are
    /// irrelevant, since every slot read back is one this call wrote first.
    /// Callers on the hot path pass a slot of [`Position::move_bufs`] rather
    /// than a freshly declared array, so this costs no per-node allocation or
    /// initialisation.
    fn ordered_alpha_moves(
        &self,
        board: &Board,
        remaining: usize,
        ply: usize,
        out: &mut [Move],
    ) -> usize {
        let mut count = 0usize;
        self.for_each_alpha_move(board, remaining, |mv| {
            out[count] = mv;
            count += 1;
        });

        if ply < MAX_KILLER_PLY {
            let (killer_first, killer_second) = {
                let killers = self.killers.borrow();
                (killers.first[ply], killers.second[ply])
            };
            let mut front = 0usize;
            for mv in [killer_first, killer_second].into_iter().flatten() {
                if let Some(offset) = out[front..count].iter().position(|&m| m == mv) {
                    out[front..=front + offset].rotate_right(1);
                    front += 1;
                }
            }
        }
        count
    }

    /// Searches an alpha node's already-ordered `moves`, narrowing the
    /// horizon as soon as a mate distance is in hand (see
    /// [`Position::eval_node`]). Returns the node's result together with the
    /// move that achieved it, present exactly when the result is `Some`, for
    /// [`Position::record_killer`] to promote.
    ///
    /// Factored out of [`Position::eval_node`]'s sequential alpha branch so
    /// that branch can call it with either [`Position::move_bufs`]'s
    /// persistent, per-ply buffer (the hot path, `ply < MAX_KILLER_PLY`) or a
    /// one-off local buffer (the rare `ply >= MAX_KILLER_PLY` case, reached
    /// only via [`UNTRACKED_PLY`]) without duplicating the search loop.
    fn search_alpha_children(
        &self,
        board: &Board,
        remaining: usize,
        ply: usize,
        cache: &Memo,
        tracked: bool,
        moves: &[Move],
    ) -> (Option<usize>, Option<Move>) {
        if tracked {
            self.publish_progress(ply, 0, moves.len() as u64);
        }

        let mut min_d = usize::MAX;
        let mut done = 0u64;
        let mut best_move: Option<Move> = None;
        for &mv in moves {
            if tracked {
                done += 1;
                self.published_done[ply].store(done, Ordering::Relaxed);
                for deeper in (ply + 1)..PROGRESS_PLIES {
                    self.published_total[deeper].store(0, Ordering::Relaxed);
                }
            }
            let mut child = board.clone();
            child.play_unchecked(mv);
            if self.forced && child.checkers().is_empty() {
                continue;
            }
            let horizon = if min_d == usize::MAX {
                remaining - 1
            } else {
                min_d.saturating_sub(1)
            };
            let timed = self.profile_root && ply == 0;
            let started = timed.then(Instant::now);
            let outcome = self.eval_node(&child, false, horizon, cache, ply + 1);
            if let Some(t) = started {
                self.root_profile.borrow_mut().push((mv, t.elapsed()));
            }
            if let Some(d) = outcome {
                if d < min_d {
                    min_d = d;
                    best_move = Some(mv);
                }
            }
        }
        let result = if min_d == usize::MAX {
            None
        } else {
            Some(min_d + 1)
        };
        (result, best_move)
    }

    /// Publishes progress at `ply` and invalidates all deeper levels.
    ///
    /// A shallower node advancing means the deeper node's move list is no
    /// longer the active frontier, so its totals are cleared to stop the
    /// display interpolating against a subtree that has been left behind.
    fn publish_progress(&self, ply: usize, done: u64, total: u64) {
        self.published_done[ply].store(done, Ordering::Relaxed);
        self.published_total[ply].store(total, Ordering::Relaxed);
        for deeper in (ply + 1)..PROGRESS_PLIES {
            self.published_total[deeper].store(0, Ordering::Relaxed);
        }
    }

    /// Handles to the per-ply progress counters, readable from another thread.
    pub fn progress_counters(&self) -> Vec<(Arc<AtomicU64>, Arc<AtomicU64>)> {
        (0..PROGRESS_PLIES)
            .map(|p| {
                (
                    Arc::clone(&self.published_done[p]),
                    Arc::clone(&self.published_total[p]),
                )
            })
            .collect()
    }

    /// A handle to the live node counter, readable from another thread.
    ///
    /// The value lags the true count by up to `NODE_PUBLISH_INTERVAL` nodes
    /// and is exact at every depth boundary.
    pub fn node_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.published_nodes)
    }

    /// Evaluate a position to get its forced-mate distance in plies.
    ///
    /// `remaining` is the search horizon: the number of plies still available.
    /// The memo is keyed on the position hash and holds an [`Entry`] per
    /// position. An exact distance answers the query outright, but only counts
    /// as a mate if it fits inside the remaining horizon. A recorded failure
    /// answers the query only when it was established at a horizon at least as
    /// deep as the one being asked about.
    ///
    /// Alpha (mating side): min over children + 1, if any child forces mate.
    /// Beta (defender): max over children + 1, only if ALL children force mate.
    ///
    /// The alpha branch narrows the horizon as it goes: once a mate at distance
    /// `min_d` is in hand, any child whose value is `>= min_d` cannot improve
    /// the minimum, so it need only be searched to horizon `min_d - 1`. A
    /// shorter mate needs *less* horizon, so lowering the bound can never prune
    /// one away.
    ///
    /// The defender's reply score is a priority: lower is searched first.
    /// Piece-type weights matter: flat 1/1/1 cost 30.5% over 3/5/7. The order
    /// matters more than the values: ascending queen, rook, minor beats
    /// descending by about 26% (C 20,688,718, F 20,716,080). The shipping set is
    /// 2/3/4; 3/5/7 measured 0.93% better on the 12-case total, and that near
    /// equivalence is why 2/3/4 was chosen. Totals sum nodes over the 12
    /// `dense_deep` cases, measured 2026-12-04.
    ///
    /// A non-checking reply that could check the attacker next ply has its
    /// score divided by `DELAY_DISCOUNT` (minimum 1), so it is searched
    /// earlier. Detection intersects the piece's attacks from the reply's
    /// destination with its attacks from the attacking king, current occupancy.
    /// The term is skipped in forced mode: the mode already restricts the
    /// attacker to checks, so a defender check threat adds little, and the
    /// reordering measured 38.8% worse on the 31-ply forced case. At 2/3/4,
    /// discount 2 was best: 14,521,753 before pawns and 14,466,733 with them,
    /// against 16,527,161 term-off, a 12.5% net win driven by the biggest cases.
    /// Some cases get worse (`m9-a` 2,014,415 to 2,922,494, `m12-c` 115,917 to
    /// 296,093); that is the accepted trade, not a regression. The 3/5/7 sweep
    /// also chose 2, 16,375,561 to 12,993,347.
    ///
    /// Pawns are covered too. Their checking squares are the attacker's pawn
    /// attacks from its own king, and reachability uses the defender pawn's push
    /// targets, not its attack set, because pawns attack diagonally but move
    /// straight; promotions are excluded. Measured: `m12-b` -33%, `corpus_111`
    /// -2.9%, `dense-13` -2.8%, total -0.38%. The hypothesis that motivated it
    /// failed: it was added to fix the `m9-a` and `m12-c` regressions, and those
    /// did not move.
    ///
    /// Both outcomes are recorded. A success sets the exact distance; a failure
    /// raises `failed_depth` to the horizon just searched, since searching the
    /// same position again no deeper cannot find anything new. A failure under a
    /// narrowed horizon yields a correspondingly weaker bound, which is safe:
    /// it simply permits fewer future hits.
    ///
    /// A node whose remaining horizon is below the position's minimum cache
    /// horizon is not inserted at all, whether it succeeded or failed. This is
    /// safe by invariant I3: a later query for the same position simply misses
    /// and searches again, returning the same answer. It costs time only, and
    /// it keeps the table's largest and least valuable rows — the shallowest
    /// horizons — out of memory.
    ///
    /// A `GameStatus::Won` board means the side to move is checkmated, which is
    /// a solution only when the defender is the one mated: on an alpha node it
    /// is the mating side that has been mated, which loses the line rather than
    /// winning it. A `GameStatus::Drawn` board covers stalemate, where the
    /// defender is not mated, so it is not a solution.
    ///
    /// On abort, the memo insert is skipped: omitting it costs a re-search and
    /// never a wrong answer, whereas inserting would record a false
    /// `failed_depth` for a node abandoned mid-search.
    ///
    /// `reconstruction_deadline`, when set, takes priority over `deadline`
    /// in the periodic expiry check below, and `deadline` is otherwise only
    /// consulted while the search has not yet been aborted. This matters for
    /// PV/root-move reconstruction, which deliberately re-arms `running`
    /// after a proven result so it can re-derive memo entries evicted during
    /// the search (see [`Position::resume_for_reconstruction`]): `deadline`
    /// is frequently already in the past at that point — that is often why
    /// reconstruction is needed at all — so consulting it instead of
    /// `reconstruction_deadline` would flip `running` back off before
    /// reconstruction could do any work.
    ///
    /// In forced mode an alpha node considers only checking moves. The
    /// `check_masks` superset is used as a cheap prefilter: any check the side
    /// to move can give has its destination in `dests` or its source in
    /// `sources`, so no check is missed. Because the superset also admits
    /// quiet moves, each generated move is additionally tested for actually
    /// giving check after it is played. The mask alone would be unsound here:
    /// unlike at the final ply, where a `GameStatus::Won` test filters the
    /// extras, there is no later test to reject a quiet move. A quiet move is
    /// simply not part of the all-checks search, so the distance returned is
    /// the shortest all-checks mate rather than the shortest mate.
    ///
    /// The per-move `board.clone()` is required because `cozy-chess` provides
    /// no `unmake`; `Board` is 104 bytes, so the cost is irreducible in the
    /// hot path.
    ///
    /// `ply` is the distance from the root of the current iteration: the
    /// driver passes 0, recursive calls pass `ply + 1`, and callers outside
    /// the progress-reporting search pass `UNTRACKED_PLY`.
    pub(crate) fn eval_node(
        &self,
        board: &Board,
        is_alpha: bool,
        remaining: usize,
        cache: &Memo,
        ply: usize,
    ) -> Option<usize> {
        let tracked = ply < PROGRESS_PLIES;
        if !self.running.load(Ordering::Relaxed) {
            self.aborted.set(true);
            return None;
        }
        match board.status() {
            GameStatus::Won => return if is_alpha { None } else { Some(0) },
            GameStatus::Drawn => return None,
            GameStatus::Ongoing => {}
        }

        if remaining == 0 {
            return None;
        }

        let nodes = self.nodes.get() + 1;
        self.nodes.set(nodes);
        if nodes & (NODE_PUBLISH_INTERVAL - 1) == 0 {
            self.published_nodes.store(nodes, Ordering::Relaxed);
            if let Some(deadline) = self.reconstruction_deadline.get() {
                if Instant::now() >= deadline {
                    self.running.store(false, Ordering::Relaxed);
                }
            } else if !self.aborted.get() {
                if let Some(deadline) = self.deadline {
                    if Instant::now() >= deadline {
                        self.running.store(false, Ordering::Relaxed);
                    }
                }
            }
        }
        let key = board.hash();
        self.probes.set(self.probes.get() + 1);
        if let Some(entry) = cache.get(key) {
            if let Some(exact) = entry.exact {
                self.exact_hits.set(self.exact_hits.get() + 1);
                let exact = exact as usize;
                return if exact <= remaining {
                    Some(exact)
                } else {
                    None
                };
            }
            if entry.failed_depth as usize >= remaining {
                self.failed_hits.set(self.failed_hits.get() + 1);
                return None;
            }
        }
        self.misses.set(self.misses.get() + 1);

        let result: Option<usize> = if is_alpha {
            if ply == 0 && self.threads > 1 && remaining >= SPLIT_MIN_REMAINING {
                let mut moves: Vec<Move> = Vec::new();
                self.for_each_alpha_move(board, remaining, |mv| moves.push(mv));
                if tracked {
                    self.publish_progress(ply, 0, moves.len() as u64);
                }
                let mut min_d = usize::MAX;
                let mut best_move: Option<Move> = None;
                if !moves.is_empty() {
                    let first_mv = moves[0];
                    if tracked {
                        self.published_done[ply].fetch_add(1, Ordering::Relaxed);
                        for deeper in (ply + 1)..PROGRESS_PLIES {
                            self.published_total[deeper].store(0, Ordering::Relaxed);
                        }
                    }
                    let mut child = board.clone();
                    child.play_unchecked(first_mv);
                    if !self.forced || !child.checkers().is_empty() {
                        let timed = self.profile_root;
                        let started = timed.then(Instant::now);
                        let outcome = self.eval_node(&child, false, remaining - 1, cache, ply + 1);
                        if let Some(t) = started {
                            self.root_profile.borrow_mut().push((first_mv, t.elapsed()));
                        }
                        if let Some(d) = outcome {
                            if d < min_d {
                                min_d = d;
                                best_move = Some(first_mv);
                            }
                        }
                    }
                }
                if moves.len() > 1 {
                    let shared_min = Arc::new(AtomicUsize::new(min_d));
                    let tail_work: Vec<(Move, Option<Board>, Self)> = moves[1..]
                        .iter()
                        .map(|&mv| {
                            let mut child = board.clone();
                            child.play_unchecked(mv);
                            if self.forced && child.checkers().is_empty() {
                                (mv, None, self.worker_clone())
                            } else {
                                (mv, Some(child), self.worker_clone())
                            }
                        })
                        .collect();
                    use rayon::prelude::*;
                    let results: Vec<(Move, Option<usize>, Self)> = tail_work
                        .into_par_iter()
                        .map(|(mv, child_opt, worker)| {
                            if tracked {
                                worker.published_done[ply].fetch_add(1, Ordering::Relaxed);
                                for deeper in (ply + 1)..PROGRESS_PLIES {
                                    worker.published_total[deeper].store(0, Ordering::Relaxed);
                                }
                            }
                            let outcome = if let Some(child) = child_opt {
                                let cur = shared_min.load(Ordering::Relaxed);
                                let horizon = if cur == usize::MAX {
                                    remaining - 1
                                } else {
                                    cur.saturating_sub(1)
                                };
                                let timed = worker.profile_root;
                                let started = timed.then(Instant::now);
                                let out = worker.eval_node(&child, false, horizon, cache, ply + 1);
                                if let Some(t) = started {
                                    worker.root_profile.borrow_mut().push((mv, t.elapsed()));
                                }
                                if let Some(d) = out {
                                    shared_min.fetch_min(d, Ordering::Relaxed);
                                }
                                out
                            } else {
                                None
                            };
                            (mv, outcome, worker)
                        })
                        .collect();
                    for (mv, outcome, worker) in results {
                        self.absorb_stats(&worker);
                        if let Some(d) = outcome {
                            if d < min_d {
                                min_d = d;
                                best_move = Some(mv);
                            }
                        }
                    }
                }
                if !self.aborted.get() {
                    if let Some(mv) = best_move {
                        self.record_killer(ply, mv);
                    }
                }
                if min_d == usize::MAX {
                    None
                } else {
                    Some(min_d + 1)
                }
            } else {
                let (result, best_move) = if ply < MAX_KILLER_PLY {
                    let mut buf = self.move_bufs[ply].borrow_mut();
                    let move_count = self.ordered_alpha_moves(board, remaining, ply, &mut buf[..]);
                    self.search_alpha_children(
                        board,
                        remaining,
                        ply,
                        cache,
                        tracked,
                        &buf[..move_count],
                    )
                } else {
                    let mut local = [KILLER_SENTINEL; MAX_LEGAL_MOVES];
                    let move_count = self.ordered_alpha_moves(board, remaining, ply, &mut local);
                    self.search_alpha_children(
                        board,
                        remaining,
                        ply,
                        cache,
                        tracked,
                        &local[..move_count],
                    )
                };
                if !self.aborted.get() {
                    if let Some(mv) = best_move {
                        self.record_killer(ply, mv);
                    }
                }
                result
            }
        } else {
            let mut max_d = 0;
            let mut all_win = true;
            let att = !board.side_to_move();
            let att_king = board.king(att);
            let att_bb = board.colors(att);
            let (att_total, att_counts) = att_move_counts(board, att);
            let occ = board.occupied();
            let check_from_bishop = get_bishop_moves(att_king, occ);
            let check_from_rook = get_rook_moves(att_king, occ);
            let check_sources = CheckSources {
                knight: get_knight_moves(att_king),
                bishop: check_from_bishop,
                rook: check_from_rook,
                queen: check_from_bishop | check_from_rook,
                pawn: get_pawn_attacks(att_king, att),
            };

            let mut scored: Vec<(i32, Move)> = Vec::new();
            board.generate_moves(|mv_list| {
                for mv in mv_list {
                    let is_cap = att_bb.has(mv.to);
                    let score = if let Some(ck_piece) = gives_direct_check(mv, board, att_king, att)
                    {
                        let att_after = if is_cap {
                            att_bb ^ mv.to.bitboard()
                        } else {
                            att_bb
                        };
                        let att_king_escapes =
                            (get_king_moves(att_king) & !att_after).len().max(1) as i32;
                        let base_check_priority: i32 = match ck_piece {
                            Piece::Queen => 2,
                            Piece::Rook => 3,
                            _ => 4,
                        };
                        let check_priority = if is_cap {
                            let cap_mat: i32 = match board.piece_on(mv.to) {
                                Some(Piece::Queen) => 9,
                                Some(Piece::Rook) => 5,
                                Some(Piece::Bishop) | Some(Piece::Knight) => 3,
                                Some(Piece::Pawn) => 1,
                                _ => 0,
                            };
                            (base_check_priority - cap_mat / 3).max(1)
                        } else {
                            base_check_priority
                        };
                        att_king_escapes * check_priority
                    } else {
                        let att_breadth = (att_total as i32
                            - if is_cap {
                                att_counts[mv.to as usize] as i32
                            } else {
                                0
                            })
                        .max(1);
                        let breadth_priority = (att_breadth * 7 / 8).max(1);
                        let score = att_breadth * breadth_priority;
                        if !self.forced && sets_up_check(mv, board, occ, &check_sources) {
                            (score / DELAY_DISCOUNT).max(1)
                        } else {
                            score
                        }
                    };
                    scored.push((score, mv));
                }
                false
            });

            if tracked {
                self.publish_progress(ply, 0, scored.len() as u64);
            }

            scored.sort_unstable_by_key(|&(k, _)| k);

            let mut done = 0u64;
            for (_, mv) in &scored {
                if tracked {
                    done += 1;
                    self.published_done[ply].store(done, Ordering::Relaxed);
                    for deeper in (ply + 1)..PROGRESS_PLIES {
                        self.published_total[deeper].store(0, Ordering::Relaxed);
                    }
                }
                let mut child = board.clone();
                child.play_unchecked(*mv);
                match self.eval_node(&child, true, remaining - 1, cache, ply + 1) {
                    Some(d) => {
                        if d > max_d {
                            max_d = d;
                        }
                    }
                    None => {
                        all_win = false;
                        break;
                    }
                }
            }
            if all_win {
                Some(max_d + 1)
            } else {
                None
            }
        };

        let existing = cache.get(key);
        let entry = match existing {
            Some(mut e) => {
                match result {
                    Some(d) => e.exact = Some(d.min(u16::MAX as usize) as u16),
                    None => {
                        let bound = remaining.min(u16::MAX as usize) as u16;
                        e.failed_depth = e.failed_depth.max(bound);
                    }
                }
                e
            }
            None => match result {
                Some(d) => Entry {
                    exact: Some(d.min(u16::MAX as usize) as u16),
                    failed_depth: 0,
                },
                None => Entry {
                    exact: None,
                    failed_depth: remaining.min(u16::MAX as usize) as u16,
                },
            },
        };
        if !self.aborted.get() {
            self.inserts.set(self.inserts.get() + 1);
            let bucket = remaining.min(HORIZON_BUCKETS - 1);
            self.horizon_inserts[bucket].set(self.horizon_inserts[bucket].get() + 1);
            cache.insert(key, entry, remaining);
        }
        result
    }

    /// Returns the forced-mate distance in plies, or `None` if there is no
    /// forced mate within `max_ply`.
    ///
    /// This is the number to compare against `bm #N`: it equals `2 * N - 1`
    /// for a correct `bm #N`. No lines are enumerated.
    pub fn mate_distance(&self) -> Option<usize> {
        let cache = self.memo_for();
        self.distance_with(&cache)
    }

    /// Like [`mate_distance`] but searches using `cache` instead of allocating
    /// a fresh one. Reusing a cache across positions is sound: entries are
    /// proven facts keyed by Zobrist hash and remain valid for any board that
    /// reaches the same position.
    pub fn mate_distance_cached(&self, cache: &PositionCache) -> Option<usize> {
        self.distance_with(&cache.0)
    }

    /// Like [`check_line`] but uses `cache` instead of allocating a fresh one.
    pub fn check_line_cached(
        &self,
        moves: &[Move],
        cache: &PositionCache,
    ) -> (Option<usize>, bool) {
        let distance = self.distance_with(&cache.0);
        let ok = self.verify_line_with(moves, &cache.0);
        (distance, ok)
    }

    /// Returns the forced-mate distance in plies, reporting progress via the
    /// callback as the iterative-deepening search proceeds.
    ///
    /// The callback receives a [`ProgressEvent::DepthStarted`] before each
    /// depth is searched and a [`ProgressEvent::DepthFinished`] after it
    /// completes. The search stops at the first depth that yields a value, so
    /// no events are emitted for depths beyond the mate distance. The result
    /// is identical to [`Position::mate_distance`].
    pub fn mate_distance_with_progress(
        &self,
        mut on_progress: impl FnMut(ProgressEvent),
    ) -> Option<usize> {
        let cache = self.memo_for();
        self.search_distance_with_progress(&cache, Some(&mut on_progress))
    }

    /// Iteratively deepens from horizon 1 to `max_ply` in steps of 2, sharing
    /// one memo, and returns the forced-mate distance in plies.
    ///
    /// The first horizon that yields a value is the exact minimum: at horizon
    /// `d` the search returns `Some(v)` with `v <= d`, the previous iteration at
    /// `d - 2` returned `None`, so nothing shorter exists, and distances from an
    /// alpha root are odd. Hence `v == d`; no minimality check is needed.
    ///
    /// Sharing the memo across iterations is what makes this cheap and is sound
    /// because the memo holds only exact distances, which are horizon-
    /// independent: a value proven at a shallower horizon is valid at a deeper
    /// one.
    pub(crate) fn search_distance(&self, cache: &Memo) -> Option<usize> {
        self.search_distance_with_progress(cache, None)
    }

    /// Iteratively deepens from horizon 1 to `max_ply` in steps of 2, sharing
    /// one memo, and returns the forced-mate distance in plies, reporting
    /// progress via the optional callback.
    ///
    /// The callback, if present, receives a [`ProgressEvent::DepthStarted`]
    /// before each depth is searched and a [`ProgressEvent::DepthFinished`]
    /// after it completes. The search stops at the first depth that yields a
    /// value, so no events are emitted for depths beyond the mate distance.
    fn search_distance_with_progress(
        &self,
        cache: &Memo,
        mut on_progress: Option<&mut dyn FnMut(ProgressEvent)>,
    ) -> Option<usize> {
        for d in (1..=self.max_ply).step_by(2) {
            if let Some(cb) = on_progress.as_deref_mut() {
                cb(ProgressEvent::DepthStarted {
                    depth: d,
                    max_ply: self.max_ply,
                });
            }
            let start = Instant::now();
            if self.profile_root {
                self.root_profile.borrow_mut().clear();
            }
            let result = self.eval_node(&self.board, true, d, cache, 0);
            let live = cache.len() as u64;
            if live > self.peak_entries.get() {
                self.peak_entries.set(live);
            }
            self.published_nodes
                .store(self.nodes.get(), Ordering::Relaxed);
            if let Some(cb) = on_progress.as_deref_mut() {
                cb(ProgressEvent::DepthFinished {
                    depth: d,
                    elapsed: start.elapsed(),
                });
            }
            if let Some(v) = result {
                return Some(v);
            }
            if self.aborted.get() {
                break;
            }
        }
        None
    }

    /// Returns one optimal forced-mate line, or `None` if there is no forced
    /// mate within `max_ply`.
    ///
    /// Walks a single line greedily from the root rather than enumerating the
    /// whole solution set, which is exponential in the number of defender moves
    /// and makes this the only viable way to obtain one line at depth.
    ///
    /// One memo is shared across the whole walk, as in [`Position::solution_graph`].
    /// At a mating-side node the first child whose distance is exactly one less
    /// than the node's is taken; at a defender node any child that has a
    /// distance at all is taken. The line ends when the distance reaches 0,
    /// which is checkmate.
    pub fn principal_variation(&self) -> Option<Vec<Move>> {
        self.principal_variation_impl(None)
    }

    /// As [`Position::principal_variation`], reporting each completed depth.
    ///
    /// The callback lets a caller emit progress during the search — a UCI
    /// `go infinite` is useless to a GUI without per-depth `info` lines.
    pub fn principal_variation_with_progress(
        &self,
        mut on_progress: impl FnMut(ProgressEvent),
    ) -> Option<Vec<Move>> {
        self.principal_variation_impl(Some(&mut on_progress))
    }

    fn principal_variation_impl(
        &self,
        mut on_progress: Option<&mut dyn FnMut(ProgressEvent)>,
    ) -> Option<Vec<Move>> {
        let cache = self.memo_for();
        let root_distance = match on_progress.as_mut() {
            Some(cb) => self.search_distance_with_progress(&cache, Some(cb)),
            None => self.search_distance_with_progress(&cache, None),
        };
        let root_distance = root_distance?;
        self.resume_for_reconstruction();
        let pv = self.walk_pv(&cache, &self.board, root_distance, true);
        self.stop_reconstruction();
        if pv.is_none() {
            self.unresolved_proof.set(Some(root_distance));
        }
        pv
    }

    /// The principal variation beginning with `first`, or `None` if that move
    /// does not achieve the position's minimum mate distance.
    ///
    /// Used for UCI `MultiPV`: every optimal root move needs its own line, and
    /// they all carry the same score, because every move listed is equally
    /// optimal. Each call performs its own search so that the public API does
    /// not expose the crate-private memo type; the cost is one search per
    /// root move rather than sharing a warm cache, which is acceptable because
    /// `MultiPV` applies to a handful of optimal moves on a position where a
    /// mate has already been found quickly.
    pub fn principal_variation_from(&self, first: Move) -> Option<Vec<Move>> {
        let cache = self.memo_for();
        let root_distance = self.search_distance_with_progress(&cache, None)?;
        self.resume_for_reconstruction();
        let mut child = self.board.clone();
        child.play_unchecked(first);
        let result = if self.forced && child.checkers().is_empty() {
            None
        } else {
            let memoised = cache
                .get(child.hash())
                .and_then(|entry| entry.exact)
                .map(|exact| exact as usize);
            let value = match memoised {
                Some(v) => Some(v),
                None => self.eval_node(&child, false, root_distance - 1, &cache, UNTRACKED_PLY),
            };
            if value != Some(root_distance - 1) {
                None
            } else {
                let mut line = vec![first];
                match self.walk_pv(&cache, &child, root_distance - 1, false) {
                    Some(rest) => {
                        line.extend(rest);
                        Some(line)
                    }
                    None => None,
                }
            }
        };
        self.stop_reconstruction();
        result
    }

    /// Replays a proven distance move by move, re-deriving each child's exact
    /// value from `cache`, falling back to a fresh [`Position::eval_node`]
    /// call on a cache miss.
    ///
    /// Returns `None` if no child carrying the expected distance can be
    /// found at some node along the way. This is not a contradiction worth
    /// crashing over: the memo is a fixed-size cache with horizon-based
    /// eviction, so a child entry can legitimately be absent even after a
    /// fully completed, never-stopped search — a later insert for an
    /// unrelated position can overwrite the bucket that held it. `panic =
    /// "abort"` is set in this crate's release profile, so treating that
    /// absence as an invariant violation (as this function used to, via an
    /// `expect`) would kill the whole process over a cache-sizing artifact
    /// rather than just failing to produce a line.
    fn walk_pv(
        &self,
        cache: &Memo,
        start_board: &Board,
        start_distance: usize,
        start_is_alpha: bool,
    ) -> Option<Vec<Move>> {
        let mut line = Vec::new();
        let mut board = start_board.clone();
        let mut distance = start_distance;
        let mut is_alpha = start_is_alpha;
        while distance > 0 {
            let mut chosen: Option<(Move, Board, usize)> = None;
            if is_alpha && self.forced {
                let masks = check_masks(&board);
                board.generate_moves_for(masks.sources, |moves| {
                    for mv in moves {
                        let Some((mv, child, value)) =
                            self.pv_child(mv, &board, is_alpha, distance, cache)
                        else {
                            continue;
                        };
                        chosen = Some((mv, child, value));
                        return true;
                    }
                    false
                });
                if chosen.is_none() {
                    board.generate_moves_for(!masks.sources, |mut moves| {
                        moves.to &= masks.dests;
                        for mv in moves {
                            let Some((mv, child, value)) =
                                self.pv_child(mv, &board, is_alpha, distance, cache)
                            else {
                                continue;
                            };
                            chosen = Some((mv, child, value));
                            return true;
                        }
                        false
                    });
                }
            } else {
                board.generate_moves(|moves| {
                    for mv in moves {
                        let Some((mv, child, value)) =
                            self.pv_child(mv, &board, is_alpha, distance, cache)
                        else {
                            continue;
                        };
                        if is_alpha {
                            chosen = Some((mv, child, value));
                            return true;
                        }
                        match &chosen {
                            None => chosen = Some((mv, child, value)),
                            Some((_, _, best_value)) if value > *best_value => {
                                chosen = Some((mv, child, value));
                            }
                            _ => {}
                        }
                    }
                    false
                });
            }
            let (mv, child, value) = chosen?;
            line.push(mv);
            board = child;
            distance = value;
            is_alpha = !is_alpha;
        }
        Some(line)
    }

    /// Evaluates one child of a principal-variation node and returns it when it
    /// belongs on the line: at a mating-side node the child's distance must be
    /// exactly one less than the node's, at a defender node any distance at all
    /// qualifies and the caller keeps the largest.
    fn pv_child(
        &self,
        mv: Move,
        board: &Board,
        is_alpha: bool,
        distance: usize,
        cache: &Memo,
    ) -> Option<(Move, Board, usize)> {
        let mut child = board.clone();
        child.play_unchecked(mv);
        if is_alpha && self.forced && child.checkers().is_empty() {
            return None;
        }
        let memoised = cache
            .get(child.hash())
            .and_then(|entry| entry.exact)
            .map(|exact| exact as usize);
        let value = match memoised {
            Some(v) => Some(v),
            None => self.eval_node(&child, !is_alpha, distance - 1, cache, UNTRACKED_PLY),
        }?;
        if is_alpha {
            (value == distance - 1).then_some((mv, child, value))
        } else {
            Some((mv, child, value))
        }
    }

    /// Returns the forced-mate distance in plies together with every root move
    /// that achieves it, or `None` if there is no forced mate within `max_ply`.
    ///
    /// All returned moves are equally good: each mates in exactly the same
    /// number of plies, which is the minimum, so the distance is reported once
    /// for the whole set rather than per move.
    ///
    /// Only the root is expanded, so this costs one search plus one ply of
    /// re-evaluation, unlike [`Position::for_each_solution`], whose cost is
    /// exponential in the number of defender moves.
    pub fn best_moves(&self) -> Option<(usize, Vec<Move>)> {
        self.best_moves_with_progress(|_| {})
    }

    /// Returns the forced-mate distance in plies and every root move achieving
    /// it, reporting search progress via the callback.
    ///
    /// The callback is driven by the iterative deepening described on
    /// [`Position::mate_distance_with_progress`]. The result is identical to
    /// [`Position::best_moves`]; sharing one memo between the search and the
    /// root expansion is what keeps the second phase to a single ply of work.
    ///
    /// When `threads > 1` (set via [`Position::with_threads`]), the second
    /// phase (re-evaluating each root move at the proven distance) runs in
    /// parallel using Rayon work-stealing. The first phase (iterative deepening
    /// to find the distance) is always sequential. Node counts at `threads > 1`
    /// are not reproducible; use `threads = 1` for regression measurement.
    pub fn best_moves_with_progress(
        &self,
        mut on_progress: impl FnMut(ProgressEvent),
    ) -> Option<(usize, Vec<Move>)> {
        let cache = Arc::new(self.memo_for());
        let root_distance = self.search_distance_with_progress(&cache, Some(&mut on_progress))?;
        self.resume_for_reconstruction();

        let mut work: Vec<(Move, Self)> = Vec::new();
        if self.forced {
            let masks = check_masks(&self.board);
            self.board.generate_moves_for(masks.sources, |moves| {
                for mv in moves {
                    work.push((mv, self.worker_clone()));
                }
                false
            });
            self.board.generate_moves_for(!masks.sources, |mut moves| {
                moves.to &= masks.dests;
                for mv in moves {
                    work.push((mv, self.worker_clone()));
                }
                false
            });
        } else {
            self.board.generate_moves(|moves| {
                for mv in moves {
                    work.push((mv, self.worker_clone()));
                }
                false
            });
        }

        let results: Vec<(Move, bool, Self)> = if self.threads <= 1 {
            work.into_iter()
                .map(|(mv, worker)| {
                    let optimal = worker.evaluate_root_move(mv, root_distance, &cache);
                    (mv, optimal, worker)
                })
                .collect()
        } else {
            use rayon::prelude::*;
            work.into_par_iter()
                .map(|(mv, worker)| {
                    let optimal = worker.evaluate_root_move(mv, root_distance, &cache);
                    (mv, optimal, worker)
                })
                .collect()
        };

        let mut best = Vec::new();
        for (mv, optimal, worker) in results {
            if optimal {
                best.push(mv);
            }
            self.absorb_stats(&worker);
        }
        self.stop_reconstruction();
        if best.is_empty() {
            self.unresolved_proof.set(Some(root_distance));
        }
        Some((root_distance, best))
    }

    /// Returns whether `mv` from the root achieves `root_distance - 1` at the
    /// defender node after playing it. Used to identify all optimal root moves.
    fn evaluate_root_move(&self, mv: Move, root_distance: usize, cache: &FixedTable) -> bool {
        let mut child = self.board.clone();
        child.play_unchecked(mv);
        if self.forced && child.checkers().is_empty() {
            return false;
        }
        let memoised = cache
            .get(child.hash())
            .and_then(|entry| entry.exact)
            .map(|exact| exact as usize);
        let value = match memoised {
            Some(v) => Some(v),
            None => self.eval_node(&child, false, root_distance - 1, cache, UNTRACKED_PLY),
        };
        value == Some(root_distance - 1)
    }
}

impl Default for Position {
    fn default() -> Self {
        Self::with_board(Board::default(), DEFAULT_MAX_PLY)
    }
}

/// Peak resident set size of the current process in megabytes.
///
/// Reads `VmHWM` from `/proc/self/status`, which is the kernel's high-water
/// mark: the maximum RSS the process has reached, not its current value.
/// Returns 0 if the file cannot be read, so non-Linux platforms degrade
/// quietly.
fn peak_rss_mb() -> usize {
    read_vm_hwm_kb().map(|kb| kb / 1024).unwrap_or(0)
}

fn read_vm_hwm_kb() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: usize = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb);
        }
    }
    None
}

/// Counts pseudo-legal move destinations for each attacker piece.
///
/// Returns the type of piece that gives a **direct** check if `mv` is played,
/// or `None` if the move does not give a direct check to `att_king`.
///
/// Only direct checks are detected (the moving piece attacks the king from
/// its destination).  Discovery checks are deferred to a later sort term.
fn gives_direct_check(mv: Move, board: &Board, att_king: Square, att: Color) -> Option<Piece> {
    let occ_after = (board.occupied() ^ mv.from.bitboard()) | mv.to.bitboard();
    let piece = mv.promotion.or_else(|| board.piece_on(mv.from))?;
    let checks = match piece {
        Piece::Knight => get_knight_moves(att_king).has(mv.to),
        Piece::Bishop => get_bishop_moves(att_king, occ_after).has(mv.to),
        Piece::Rook => get_rook_moves(att_king, occ_after).has(mv.to),
        Piece::Queen => {
            (get_bishop_moves(att_king, occ_after) | get_rook_moves(att_king, occ_after)).has(mv.to)
        }
        Piece::Pawn => get_pawn_attacks(att_king, att).has(mv.to),
        Piece::King => false,
    };
    if checks {
        Some(piece)
    } else {
        None
    }
}

/// The squares from which each piece type would check the attacking king,
/// computed once per defender node.
///
/// Grouped into named fields rather than passed as five positional `BitBoard`
/// arguments: transposing two of those at the call site would compile, and
/// because these values only affect move ordering, no test would fail. The
/// symptom would be a node-count drift indistinguishable from noise.
struct CheckSources {
    knight: BitBoard,
    bishop: BitBoard,
    rook: BitBoard,
    queen: BitBoard,
    pawn: BitBoard,
}

/// Returns whether a non-checking defender move lands on a square from which
/// that piece could check the attacking king on its next move.
///
/// This is an ordering heuristic only, so approximation is safe. The occupancy
/// consulted is the pre-move occupancy.
fn sets_up_check(mv: Move, board: &Board, occ: BitBoard, sources: &CheckSources) -> bool {
    match board.piece_on(mv.from) {
        Some(Piece::Knight) => !(get_knight_moves(mv.to) & sources.knight).is_empty(),
        Some(Piece::Bishop) => !(get_bishop_moves(mv.to, occ) & sources.bishop).is_empty(),
        Some(Piece::Rook) => !(get_rook_moves(mv.to, occ) & sources.rook).is_empty(),
        Some(Piece::Queen) => !((get_bishop_moves(mv.to, occ) | get_rook_moves(mv.to, occ))
            & sources.queen)
            .is_empty(),
        Some(Piece::Pawn) if mv.promotion.is_none() => {
            let def = board.side_to_move();
            let r = mv.to.rank() as usize;
            let f = mv.to.file();
            let (fwd_r, start_r, last_r) = if def == Color::White {
                (r.checked_add(1), 1usize, 7usize)
            } else {
                (r.checked_sub(1), 6usize, 0usize)
            };
            let mut found = false;
            if let Some(fr) = fwd_r {
                if fr < 8 && fr != last_r {
                    let single = Square::new(f, Rank::index(fr));
                    if !occ.has(single) {
                        found = sources.pawn.has(single);
                        if r == start_r {
                            let dfr = if def == Color::White {
                                fr + 1
                            } else {
                                fr.wrapping_sub(1)
                            };
                            if dfr < 8 {
                                let double = Square::new(f, Rank::index(dfr));
                                found = found || (!occ.has(double) && sources.pawn.has(double));
                            }
                        }
                    }
                }
            }
            found
        }
        _ => false,
    }
}

/// Returns `(total, per_square)` where `per_square[sq as usize]` is the
/// count for the piece at `sq`. Pieces at empty squares return 0. The count
/// is used by the weighted defender sort to order captures by the mobility
/// of the piece being removed: capturing a high-mobility piece eliminates
/// more of the attacker's future options than capturing a low-mobility one.
///
/// Pins and king safety are ignored; pseudo-legal counts are good enough for
/// ordering and avoid the full legal-move-generation overhead.
fn att_move_counts(board: &Board, att: Color) -> (u32, [u16; 64]) {
    let occ = board.occupied();
    let not_att = !board.colors(att);
    let def = !att;
    let mut counts = [0u16; 64];
    let mut total = 0u32;
    for sq in board.colors(att) {
        let n = match board.piece_on(sq) {
            Some(Piece::Knight) => (get_knight_moves(sq) & not_att).len(),
            Some(Piece::Bishop) => (get_bishop_moves(sq, occ) & not_att).len(),
            Some(Piece::Rook) => (get_rook_moves(sq, occ) & not_att).len(),
            Some(Piece::Queen) => {
                ((get_rook_moves(sq, occ) | get_bishop_moves(sq, occ)) & not_att).len()
            }
            Some(Piece::King) => (get_king_moves(sq) & not_att).len(),
            Some(Piece::Pawn) => {
                let caps = (get_pawn_attacks(sq, att) & board.colors(def)).len();
                let r = sq.rank() as usize;
                let f = sq.file();
                let (fwd_r, start_r) = if att == Color::White {
                    (r.checked_add(1), 1usize)
                } else {
                    (r.checked_sub(1), 6usize)
                };
                let fwd_steps = fwd_r.map_or(0u32, |fr| {
                    if fr >= 8 {
                        return 0;
                    }
                    let fwd_sq = Square::new(f, Rank::index(fr));
                    if occ.has(fwd_sq) {
                        return 0;
                    }
                    let double = r == start_r && {
                        let dfr = if att == Color::White { fr + 1 } else { fr - 1 };
                        dfr < 8 && !occ.has(Square::new(f, Rank::index(dfr)))
                    };
                    1 + double as u32
                });
                caps + fwd_steps
            }
            None => 0,
        };
        counts[sq as usize] = n as u16;
        total += n;
    }
    (total, counts)
}

/// A reusable search memo for a single worker thread.
///
/// Obtain one via [`Position::new_cache`] and pass it to
/// [`Position::mate_distance_cached`] or [`Position::check_line_cached`].
/// A single `PositionCache` may be reused across many positions: entries are
/// proven facts (exact mate distance, or proven-no-mate-within-N bounds) keyed
/// by Zobrist hash, so a hit from an earlier position is still valid for any
/// later position that reaches the same board.
pub struct PositionCache(FixedTable);

impl Position {
    /// Allocates a fresh cache sized according to this position's `--memo-mb`
    /// setting. Pass the result to [`mate_distance_cached`] or
    /// [`check_line_cached`] and reuse it across positions on the same thread.
    ///
    /// Note on memory: with N concurrent workers each holding a cache, the
    /// address-space reservation is `N * memo_mb`. Because [`zeroed_slots`]
    /// uses `alloc_zeroed` + `MADV_HUGEPAGE`, resident memory only tracks pages
    /// actually touched — far less than the full reservation.
    pub fn new_cache(&self) -> PositionCache {
        PositionCache(self.memo_for())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mate-in-2: `a5a7` forks the queen and king, the queen takes the
    /// rook, and `h6h8` mates.
    const MATE_IN_2_FEN: &str = "8/4k3/7R/R7/8/8/8/K7 w - - 0 1";

    /// A mate-in-4 with 93 lines and 93 distinct positions.
    const MATE_IN_4_FEN: &str = "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1";

    #[test]
    fn mate_distance_is_three_for_mate_in_2() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert_eq!(p.mate_distance(), Some(3));
    }

    /// The mate needs three plies; a two-ply horizon cannot see it.
    #[test]
    fn mate_distance_is_none_below_true_distance() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 1);
        assert_eq!(p.mate_distance(), None);
    }

    #[test]
    fn best_moves_returns_every_optimal_root_move() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let (plies, moves) = p.best_moves().expect("forced mate");
        assert_eq!(plies, 7);
        let mut rendered: Vec<String> = moves
            .iter()
            .map(|m| cozy_chess::util::display_uci_move(&p.board, *m).to_string())
            .collect();
        rendered.sort();
        assert_eq!(rendered, vec!["d4d5".to_string(), "g5f5".to_string()]);
    }

    #[test]
    fn best_moves_match_the_first_moves_of_every_solution_line() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let (_, moves) = p.best_moves().expect("forced mate");
        let mut from_best: Vec<String> = moves.iter().map(|m| m.to_string()).collect();
        from_best.sort();
        from_best.dedup();
        let mut from_lines = Vec::new();
        p.for_each_solution(|line| from_lines.push(line[0].to_string()));
        from_lines.sort();
        from_lines.dedup();
        assert_eq!(from_best, from_lines);
    }

    #[test]
    fn best_moves_without_a_mate_is_none() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 3);
        assert_eq!(p.best_moves(), None);
    }

    #[test]
    fn best_moves_agrees_with_mate_distance() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        let (plies, moves) = p.best_moves().expect("forced mate");
        assert_eq!(Some(plies), p.mate_distance());
        assert!(!moves.is_empty());
    }

    /// The principal variation of the K+Q mate-in-4 is a seven-ply line that
    /// `verify_line` accepts, and it starts with one of the two known optimal
    /// first moves.
    #[test]
    fn principal_variation_is_verified_optimal_line_for_mate_in_4() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let pv = p.principal_variation().expect("forced mate");
        assert_eq!(pv.len(), 7);
        assert!(p.verify_line(&pv));
        let first = pv[0].to_string();
        assert!(
            first == "d4d5" || first == "g5f5",
            "unexpected first move {first}"
        );
    }

    /// A three-ply horizon cannot see the seven-ply mate, so no line exists.
    #[test]
    fn principal_variation_is_none_below_true_distance() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 3);
        assert_eq!(p.principal_variation(), None);
    }

    /// A one-ply mate yields a one-move line that `verify_line` accepts.
    #[test]
    fn principal_variation_is_single_move_for_mate_in_1() {
        let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
        let p = Position::new(fen.to_string(), 1);
        let pv = p.principal_variation().expect("forced mate");
        assert_eq!(pv.len(), 1);
        assert!(p.verify_line(&pv));
    }

    /// A mate at depth 7 stops the deepening, so the events interleave
    /// `Started{1}, Finished{1}, Started{3}, Finished{3}, Started{5},
    /// Finished{5}, Started{7}, Finished{7}` and nothing beyond.
    #[test]
    fn progress_events_stop_at_mate_depth() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let mut events = Vec::new();
        let result = p.mate_distance_with_progress(|e| events.push(e));
        assert_eq!(result, Some(7));
        let sequence: Vec<(bool, usize)> = events
            .iter()
            .map(|e| match e {
                ProgressEvent::DepthStarted { depth, .. } => (true, *depth),
                ProgressEvent::DepthFinished { depth, .. } => (false, *depth),
            })
            .collect();
        assert_eq!(
            sequence,
            vec![
                (true, 1),
                (false, 1),
                (true, 3),
                (false, 3),
                (true, 5),
                (false, 5),
                (true, 7),
                (false, 7)
            ]
        );
    }

    #[test]
    fn progress_events_report_all_depths_when_no_mate() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 3);
        let mut events = Vec::new();
        let result = p.mate_distance_with_progress(|e| events.push(e));
        assert_eq!(result, None);
        let started: Vec<usize> = events
            .iter()
            .filter_map(|e| match e {
                ProgressEvent::DepthStarted { depth, .. } => Some(*depth),
                _ => None,
            })
            .collect();
        assert_eq!(started, vec![1, 3]);
        let finished: Vec<usize> = events
            .iter()
            .filter_map(|e| match e {
                ProgressEvent::DepthFinished { depth, .. } => Some(*depth),
                _ => None,
            })
            .collect();
        assert_eq!(finished, vec![1, 3]);
    }

    #[test]
    fn progress_result_matches_mate_distance() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let plain = p.mate_distance();
        let mut events = Vec::new();
        let with_progress = p.mate_distance_with_progress(|e| events.push(e));
        assert_eq!(plain, with_progress);
    }

    /// A K+R endgame where the optimal mate begins with a quiet rook move,
    /// so the forced (all-checks) search finds no mate within the horizon.
    #[test]
    fn forced_mate_is_none_when_optimal_mate_needs_a_quiet_move() {
        let fen = "8/7k/8/8/8/8/1K6/R7 w - - 0 1";
        let p = Position::new(fen.to_string(), 9).with_forced();
        assert_eq!(p.mate_distance(), None);
    }

    /// A mate-in-1 is a check by definition, so the forced and ordinary
    /// distances agree.
    #[test]
    fn forced_mate_equals_ordinary_mate_for_mate_in_1() {
        let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
        let p = Position::new(fen.to_string(), 1).with_forced();
        assert_eq!(p.mate_distance(), Some(1));
        let pv = p.principal_variation().expect("forced mate");
        assert_eq!(pv.len(), 1);
        assert!(p.verify_line(&pv));
    }

    /// In forced mode the principal variation contains only checks by the
    /// mating side: every even-indexed move puts the defender in check.
    #[test]
    fn forced_principal_variation_contains_only_checks() {
        let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
        let p = Position::new(fen.to_string(), 1).with_forced();
        let pv = p.principal_variation().expect("forced mate");
        let mut board = p.board.clone();
        for (i, mv) in pv.iter().enumerate() {
            board.play_unchecked(*mv);
            if i % 2 == 0 {
                assert!(
                    !board.checkers().is_empty(),
                    "mating-side move {} is not a check",
                    mv
                );
            }
        }
    }

    /// `best_moves` in forced mode returns only checking root moves.
    #[test]
    fn forced_best_moves_are_all_checks() {
        let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
        let p = Position::new(fen.to_string(), 1).with_forced();
        let (_, moves) = p.best_moves().expect("forced mate");
        for mv in &moves {
            let mut child = p.board.clone();
            child.play_unchecked(*mv);
            assert!(
                !child.checkers().is_empty(),
                "root move {} is not a check",
                mv
            );
        }
    }

    /// Regression test. `check_masks` returns a deliberate superset of the
    /// checking moves, and `sources` always includes the mating side's own king,
    /// so every king move is generated. Before each generated move was tested
    /// for actually giving check, forced mode reported `mate in 4` here with the
    /// quiet king move Kf5 among the answers.
    #[test]
    fn forced_mode_rejects_quiet_moves_that_the_mask_admits() {
        let fen = "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1";
        let ordinary = Position::new(fen.to_string(), 7);
        assert_eq!(ordinary.mate_distance(), Some(7));
        let forced = Position::new(fen.to_string(), 7).with_forced();
        assert_eq!(
            forced.mate_distance(),
            None,
            "the only mates here need a quiet king move, so there is no all-checks mate"
        );
    }

    /// Every mating-side move of a forced principal variation must give check,
    /// and `verify_line` must accept the line the search produced.
    ///
    /// The second assertion is the valuable one: `verify_line` implements the
    /// all-checks rule independently of the search, so agreement between them is
    /// the real invariant. They disagreed before the per-move check test existed.
    #[test]
    fn forced_principal_variations_are_all_checks_and_verify() {
        let cases = [
            "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1",
            "8/4k3/7R/R7/8/8/8/K7 w - - 0 1",
            "rn1r2k1/1pq2p1p/p2p1bpB/3P4/P3Q3/2PB4/5PPP/2R1R1K1 w - - 0 1",
        ];
        for fen in cases {
            let p = Position::new(fen.to_string(), 5).with_forced();
            let pv = p
                .principal_variation()
                .unwrap_or_else(|| panic!("{fen}: expected a forced mate"));
            assert!(
                p.verify_line(&pv),
                "{fen}: verify_line rejected the search's own principal variation"
            );
            let mut board = p.board.clone();
            for (i, mv) in pv.iter().enumerate() {
                board.play_unchecked(*mv);
                if i % 2 == 0 {
                    assert!(
                        !board.checkers().is_empty(),
                        "{fen}: mating-side move {mv} is not a check"
                    );
                }
            }
        }
    }

    /// A budget of zero stops the search almost immediately, and the result must
    /// be reported as truncated rather than as an absence of mate.
    #[test]
    fn an_expired_budget_truncates_rather_than_claiming_no_mate() {
        let fen = "7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1";
        let p = Position::new(fen.to_string(), 13).with_time_budget(Duration::from_millis(1));
        let _ = p.mate_distance();
        assert!(
            p.was_truncated(),
            "a 1 ms budget on a 9 s search must truncate"
        );
    }

    /// The mechanism must be completely inert when no budget and no flag are set.
    #[test]
    fn an_unbudgeted_search_is_never_truncated() {
        let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
        let p = Position::new(fen.to_string(), 1);
        assert_eq!(p.mate_distance(), Some(1));
        assert!(!p.was_truncated());
    }

    /// An external flag cleared before the search starts stops it at the root.
    #[test]
    fn a_cleared_flag_stops_the_search_immediately() {
        let fen = "7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1";
        let flag = Arc::new(AtomicBool::new(false));
        let p = Position::new(fen.to_string(), 13).with_stop_flag(flag);
        assert_eq!(p.mate_distance(), None);
        assert!(p.was_truncated());
    }

    /// THE IMPORTANT ONE. A truncated search must not leave false facts behind.
    /// A separate, unbudgeted `Position` on the same FEN must reach the same
    /// answer it would have reached with no truncated run having happened.
    ///
    /// The memo is per-search today, so this test cannot observe cross-Position
    /// poisoning; it is the shape of the assertion that matters — it will
    /// strengthen automatically once tables are shared.
    #[test]
    fn truncation_does_not_poison_a_later_search() {
        let fen = "8/4k3/7R/R7/8/8/8/K7 w - - 0 1";
        let truncated = Position::new(fen.to_string(), 5).with_time_budget(Duration::from_nanos(1));
        let _ = truncated.mate_distance();
        let clean = Position::new(fen.to_string(), 5);
        assert_eq!(clean.mate_distance(), Some(3), "mate in 2 is 3 plies");
    }

    /// Regression pin for a false "search truncated" report on a search that
    /// was never stopped. `resume_for_reconstruction` once ran unconditionally
    /// after every successful search, arming `reconstruction_deadline` before
    /// `best_moves_with_progress`'s root-move enumeration; on any position
    /// whose enumeration alone outran `RECONSTRUCTION_BUDGET`, the budget
    /// expired mid-enumeration and the next `eval_node` call set `aborted`
    /// from a `running` the budget itself had turned off, not an external
    /// `stop`. A non-aborted search must leave `reconstruction_deadline`
    /// untouched: it already has the unbounded re-derivation fallback a
    /// non-aborted search has always had, and arming a budget on top of that
    /// can only turn a slow-but-correct answer into a false truncation.
    #[test]
    fn resume_for_reconstruction_is_a_noop_for_a_search_that_completed_normally() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let _ = p.mate_distance();
        assert!(!p.was_truncated());
        p.resume_for_reconstruction();
        assert!(
            p.reconstruction_deadline.get().is_none(),
            "a non-aborted search must not arm a reconstruction budget"
        );
    }

    /// The other half of the gate: a search that genuinely was stopped
    /// externally must still get its budget armed, so PV reconstruction can
    /// re-derive evicted memo entries; and once reconstruction is done,
    /// `stop_reconstruction` must clear the budget so it cannot govern
    /// anything that runs on the same `Position` afterwards.
    #[test]
    fn resume_for_reconstruction_arms_only_after_a_genuine_stop_and_disarms_after() {
        let fen = "7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1";
        let flag = Arc::new(AtomicBool::new(false));
        let p = Position::new(fen.to_string(), 13).with_stop_flag(flag);
        let _ = p.mate_distance();
        assert!(p.was_truncated());

        p.resume_for_reconstruction();
        assert!(
            p.reconstruction_deadline.get().is_some(),
            "a genuinely stopped search must have its budget armed"
        );

        p.stop_reconstruction();
        assert!(
            p.reconstruction_deadline.get().is_none(),
            "the budget must not outlive the reconstruction attempt that armed it"
        );
    }

    /// Deterministic pin for the graceful bail `walk_pv` must take when PV
    /// reconstruction cannot consult the memo, rather than racing a real
    /// `RECONSTRUCTION_BUDGET` expiry: `running` false (the state the budget
    /// leaves behind once it expires) plus a cache with no entries for this
    /// walk reproduces exactly what an expired budget looks like to
    /// `pv_child`, on a position with a real, independently-verified mate.
    /// `walk_pv` must return `None`, never panic — the `expect` this
    /// replaced would have aborted the whole process here, because
    /// `panic = "abort"` is set in `[profile.release]`.
    #[test]
    fn walk_pv_returns_none_instead_of_panicking_when_the_memo_cannot_be_consulted() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let root_distance = p.mate_distance().expect("forced mate");
        p.running.store(false, Ordering::Relaxed);
        let empty_cache = p.memo_for();
        assert_eq!(p.walk_pv(&empty_cache, &p.board, root_distance, true), None);
    }

    #[test]
    fn principal_variation_with_progress_matches_the_plain_form() {
        let fen = "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1";
        let plain = Position::new(fen.to_string(), 7).principal_variation();
        let mut depths = Vec::new();
        let reported = Position::new(fen.to_string(), 7).principal_variation_with_progress(|e| {
            if let ProgressEvent::DepthFinished { depth, .. } = e {
                depths.push(depth);
            }
        });
        assert_eq!(plain, reported, "the two forms must return the same line");
        assert!(!depths.is_empty(), "at least one depth should be reported");
    }

    /// A ply above 127 must panic immediately rather than silently truncating
    /// a proven mate distance in the transposition table's 7-bit field.
    #[test]
    #[should_panic(expected = "exceeds MAX_TABLE_PLY")]
    fn max_ply_above_127_panics() {
        Position::new(MATE_IN_2_FEN.to_string(), 129);
    }

    /// Regression canary for defender-side ordering and pruning.
    ///
    /// A mature specialist solver once shipped a bug that lost this mate, so it
    /// is a known-tricky position for exactly the kind of heuristics we add at
    /// defender nodes. The mate is `Qxd1+`; no ordering or pruning may lose it.
    #[test]
    fn defender_heuristic_canary_known_tricky_mate() {
        let p = Position::new("8/8/8/8/8/8/4KP2/R1Qn3k w - - 0 1".to_string(), 3);
        assert_eq!(
            p.mate_distance(),
            Some(3),
            "known-tricky mate must be found"
        );
    }
}
