use super::constants::*;
use super::types::{ChessLines, ChessMoves};
use cozy_chess::{
    get_bishop_moves, get_knight_moves, get_pawn_attacks, get_rook_moves, BitBoard, Board,
    GameStatus, Move, Piece, Rank, Square,
};
use hashbrown::HashMap;
use std::cell::Cell;
use std::hash::{BuildHasherDefault, Hasher};
use std::str::FromStr;
use std::time::{Duration, Instant};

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
    exact: Option<u16>,
    failed_depth: u16,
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

/// One position in the solution DAG.
pub struct SolutionNode {
    /// Distance to mate in plies from this position.
    pub distance: usize,
    /// True when the mating side is to move.
    pub mating_side_to_move: bool,
    /// Outgoing edges: a move and the index of the position it reaches.
    pub edges: Vec<(Move, u32)>,
}

/// The complete set of forced-mate lines, with transpositions merged.
///
/// Node 0 is the root position. Every edge goes to a node of strictly smaller
/// `distance`, so the graph is acyclic and a visited set is enough to avoid
/// revisiting positions; no cycle detection is needed.
pub struct SolutionGraph {
    /// The nodes, with node 0 being the root position.
    pub nodes: Vec<SolutionNode>,
}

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
    /// Inserts skipped by the minimum cache horizon.
    pub insert_skips: u64,
    /// Largest number of live memo entries seen.
    pub peak_entries: u64,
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
    insert_skips: Cell<u64>,
    nodes: Cell<u64>,
    peak_entries: Cell<u64>,
    /// Nodes whose remaining horizon is below this value are not memoised.
    /// The default of 1 inserts every non-terminal node, reproducing the
    /// unfiltered table; raising it trades memory for recomputation.
    min_cache_horizon: usize,
}

impl Position {
    /// Create a position from a FEN string and a maximum search depth in plies.
    ///
    /// # Panics
    ///
    /// Panics if `max_ply` is even, or if `fen` does not parse as a valid FEN.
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
    fn with_board(board: Board, max_ply: usize) -> Self {
        Self {
            max_ply,
            board,
            probes: Cell::new(0),
            exact_hits: Cell::new(0),
            failed_hits: Cell::new(0),
            misses: Cell::new(0),
            inserts: Cell::new(0),
            insert_skips: Cell::new(0),
            nodes: Cell::new(0),
            peak_entries: Cell::new(0),
            min_cache_horizon: 1,
        }
    }

    /// Sets the minimum remaining horizon at which a node may be memoised.
    ///
    /// A node whose query horizon is below this value is not inserted, so the
    /// table keeps only entries that answer questions more expensive than a
    /// move generation to recompute. The default is 1, which inserts every
    /// non-terminal node. Omitting an insert is always safe: a later miss
    /// triggers a real search and returns the same answer, so no false fact can
    /// enter the memo.
    pub fn with_min_cache_horizon(mut self, horizon: usize) -> Self {
        self.min_cache_horizon = horizon;
        self
    }

    /// Returns a snapshot of the search counters.
    ///
    /// The live counters are `Cell`s so `eval_node` can update them through
    /// `&self`; this copies them into one plain value for reporting.
    pub fn stats(&self) -> SearchStats {
        SearchStats {
            nodes: self.nodes.get(),
            probes: self.probes.get(),
            exact_hits: self.exact_hits.get(),
            failed_hits: self.failed_hits.get(),
            misses: self.misses.get(),
            inserts: self.inserts.get(),
            insert_skips: self.insert_skips.get(),
            peak_entries: self.peak_entries.get(),
        }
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
    pub(crate) fn eval_node(
        &self,
        board: &Board,
        is_alpha: bool,
        remaining: usize,
        cache: &mut Memo,
    ) -> Option<usize> {
        match board.status() {
            GameStatus::Won => return if is_alpha { None } else { Some(0) },
            GameStatus::Drawn => return None,
            GameStatus::Ongoing => {}
        }

        if remaining == 0 {
            return None;
        }

        self.nodes.set(self.nodes.get() + 1);
        let key = board.hash();
        self.probes.set(self.probes.get() + 1);
        if let Some(entry) = cache.get(&key).copied() {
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
            let mut min_d = usize::MAX;
            let mut evaluate = |mv: Move| {
                let mut child = board.clone();
                child.play_unchecked(mv);
                let horizon = if min_d == usize::MAX {
                    remaining - 1
                } else {
                    min_d.saturating_sub(1)
                };
                if let Some(d) = self.eval_node(&child, false, horizon, cache) {
                    if d < min_d {
                        min_d = d;
                    }
                }
            };
            if remaining == 1 {
                #[cfg(debug_assertions)]
                validate_check_gen(board);
                let masks = check_masks(board);
                board.generate_moves_for(masks.sources, |moves| {
                    for mv in moves {
                        evaluate(mv);
                    }
                    false
                });
                board.generate_moves_for(!masks.sources, |mut moves| {
                    moves.to &= masks.dests;
                    for mv in moves {
                        evaluate(mv);
                    }
                    false
                });
            } else {
                board.generate_moves(|moves| {
                    for mv in moves {
                        evaluate(mv);
                    }
                    false
                });
            }
            if min_d == usize::MAX {
                None
            } else {
                Some(min_d + 1)
            }
        } else {
            let mut max_d = 0;
            let mut all_win = true;
            let enemy = board.colors(!board.side_to_move());
            board.generate_moves(|mut moves| {
                moves.to &= enemy;
                for mv in moves {
                    let mut child = board.clone();
                    child.play_unchecked(mv);
                    match self.eval_node(&child, true, remaining - 1, cache) {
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
                !all_win
            });
            if all_win {
                board.generate_moves(|mut moves| {
                    moves.to &= !enemy;
                    for mv in moves {
                        let mut child = board.clone();
                        child.play_unchecked(mv);
                        match self.eval_node(&child, true, remaining - 1, cache) {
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
                    !all_win
                });
            }
            if all_win {
                Some(max_d + 1)
            } else {
                None
            }
        };

        if remaining < self.min_cache_horizon {
            self.insert_skips.set(self.insert_skips.get() + 1);
            return result;
        }

        let entry = cache.entry(key).or_default();
        self.inserts.set(self.inserts.get() + 1);
        match result {
            Some(d) => entry.exact = Some(d.min(u16::MAX as usize) as u16),
            None => {
                let bound = remaining.min(u16::MAX as usize) as u16;
                entry.failed_depth = entry.failed_depth.max(bound);
            }
        }
        result
    }

    /// Returns the forced-mate distance in plies, or `None` if there is no
    /// forced mate within `max_ply`.
    ///
    /// This is the number to compare against `bm #N`: it equals `2 * N - 1`
    /// for a correct `bm #N`. No lines are enumerated.
    pub fn mate_distance(&self) -> Option<usize> {
        let mut cache = Memo::default();
        self.distance_with(&mut cache)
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
        let mut cache = Memo::default();
        self.search_distance_with_progress(&mut cache, Some(&mut on_progress))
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
    pub(crate) fn search_distance(&self, cache: &mut Memo) -> Option<usize> {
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
        cache: &mut Memo,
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
            let result = self.eval_node(&self.board, true, d, cache);
            let live = cache.len() as u64;
            if live > self.peak_entries.get() {
                self.peak_entries.set(live);
            }
            if let Some(cb) = on_progress.as_deref_mut() {
                cb(ProgressEvent::DepthFinished {
                    depth: d,
                    elapsed: start.elapsed(),
                });
            }
            if let Some(v) = result {
                return Some(v);
            }
        }
        None
    }

    /// Returns the forced-mate distance in plies, or `None` if there is no
    /// forced mate within `max_ply`, using the supplied memo.
    fn distance_with(&self, cache: &mut Memo) -> Option<usize> {
        self.search_distance(cache)
    }

    /// Returns true if `moves` is an optimal forced-mate line from this
    /// position.
    ///
    /// The line is walked from the root, maintaining a memo across the walk.
    /// At each mating-side move (even index, since the root side to move is
    /// the mating side) the move is optimal only if the child's distance is
    /// exactly one less than the current node's distance. At each defender
    /// move (odd index) the defender may play anything legal, so only the
    /// child having *some* distance is required. Every move must be legal in
    /// its position, and the line must end in checkmate with the final
    /// position's distance being 0.
    pub fn verify_line(&self, moves: &[Move]) -> bool {
        let mut cache = Memo::default();
        self.verify_line_with(moves, &mut cache)
    }

    /// Returns true if `moves` is an optimal forced-mate line from this
    /// position, using the supplied memo.
    ///
    /// A line longer than the search horizon cannot be an optimal mate line, so
    /// it is rejected up front.
    fn verify_line_with(&self, moves: &[Move], cache: &mut Memo) -> bool {
        if moves.len() > self.max_ply {
            return false;
        }
        let Some(root_distance) = self.search_distance(cache) else {
            return false;
        };
        let mut board = self.board.clone();
        let mut remaining = self.max_ply;
        let mut distance = root_distance;
        for (i, mv) in moves.iter().enumerate() {
            if !board.is_legal(*mv) {
                return false;
            }
            board.play_unchecked(*mv);
            remaining -= 1;
            let is_alpha = i % 2 == 0;
            let child_distance = self
                .eval_node(&board, !is_alpha, remaining, cache)
                .or_else(|| (is_alpha && board.status() == GameStatus::Won).then_some(0));
            let Some(child_distance) = child_distance else {
                return false;
            };
            if is_alpha && child_distance != distance - 1 {
                return false;
            }
            distance = child_distance;
        }
        board.status() == GameStatus::Won && distance == 0
    }

    /// Returns the forced-mate distance and whether `moves` is an optimal
    /// line, sharing a single memo between the two.
    pub fn check_line(&self, moves: &[Move]) -> (Option<usize>, bool) {
        let mut cache = Memo::default();
        let distance = self.distance_with(&mut cache);
        let ok = self.verify_line_with(moves, &mut cache);
        (distance, ok)
    }

    /// Builds the solution DAG, or returns `None` if there is no forced mate
    /// within `max_ply`.
    ///
    /// Every position reachable on optimal play is one node, so transpositions
    /// — the same position reached by different move orders — are merged. This
    /// is a deep, sparse-endgame optimisation rather than a general one: on
    /// K+R mate in 12 it reduces 2,013,121 lines to 3,103 nodes (about 649×),
    /// and on K+2B mate in 14 it reduces more than 214 million lines to 30,857
    /// nodes. On shallow positions it can be no help at all: a heavy middlegame
    /// `#4` has 10,543 lines but 12,116 nodes, slightly larger. The flat line
    /// output therefore remains the default.
    ///
    /// The walk mirrors `collect_solutions`: a mating-side node follows only
    /// children whose distance is exactly one less, and a defender node follows
    /// every child whose distance is at most one less. Distance strictly
    /// decreases along every edge, so the graph is acyclic.
    pub fn solution_graph(&self) -> Option<SolutionGraph> {
        let mut cache = Memo::default();
        let root_distance = self.search_distance(&mut cache)?;
        let mut graph = SolutionGraph { nodes: Vec::new() };
        let mut index = HashMap::<u64, u32>::new();
        self.build_graph_node(
            &self.board,
            root_distance,
            true,
            &mut graph,
            &mut index,
            &mut cache,
        );
        Some(graph)
    }

    /// Adds `board` and everything reachable from it on optimal play to
    /// `graph`, returning the node index for `board`.
    ///
    /// A position already in `index` is not expanded again; that is what merges
    /// transpositions. The node is inserted before its children are visited, so
    /// a repeat arrival returns the existing index.
    fn build_graph_node(
        &self,
        board: &Board,
        distance: usize,
        is_alpha: bool,
        graph: &mut SolutionGraph,
        index: &mut HashMap<u64, u32>,
        cache: &mut Memo,
    ) -> u32 {
        let hash = board.hash();
        if let Some(&existing) = index.get(&hash) {
            return existing;
        }

        let node_index = graph.nodes.len() as u32;
        index.insert(hash, node_index);
        graph.nodes.push(SolutionNode {
            distance,
            mating_side_to_move: is_alpha,
            edges: Vec::new(),
        });

        if board.status() == GameStatus::Won || distance == 0 {
            return node_index;
        }

        let mut edges = Vec::new();
        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);
                let child_value = cache
                    .get(&child.hash())
                    .and_then(|entry| entry.exact)
                    .map(|exact| exact as usize)
                    .or_else(|| self.eval_node(&child, !is_alpha, distance - 1, cache));
                let Some(child_value) = child_value else {
                    continue;
                };
                let follow = if is_alpha {
                    child_value == distance - 1
                } else {
                    child_value < distance
                };
                if !follow {
                    continue;
                }
                let child_index =
                    self.build_graph_node(&child, child_value, !is_alpha, graph, index, cache);
                edges.push((mv, child_index));
            }
            false
        });
        graph.nodes[node_index as usize].edges = edges;

        node_index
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
        let mut cache = Memo::default();
        let root_distance = self.search_distance(&mut cache)?;
        let mut line = Vec::new();
        let mut board = self.board.clone();
        let mut distance = root_distance;
        let mut is_alpha = true;
        while distance > 0 {
            let mut chosen_move = None;
            let mut chosen_child = None;
            let mut chosen_value = 0;
            let mut best_value = 0;
            let current = board.clone();
            current.generate_moves(|moves| {
                for mv in moves {
                    let mut child = current.clone();
                    child.play_unchecked(mv);
                    let memoised = cache
                        .get(&child.hash())
                        .and_then(|entry| entry.exact)
                        .map(|exact| exact as usize);
                    let value = match memoised {
                        Some(v) => Some(v),
                        None => self.eval_node(&child, !is_alpha, distance - 1, &mut cache),
                    };
                    let Some(value) = value else {
                        continue;
                    };
                    if is_alpha {
                        if value != distance - 1 {
                            continue;
                        }
                        chosen_move = Some(mv);
                        chosen_child = Some(child);
                        chosen_value = value;
                        return true;
                    } else {
                        if value > best_value {
                            best_value = value;
                            chosen_move = Some(mv);
                            chosen_child = Some(child);
                            chosen_value = value;
                        }
                    }
                }
                false
            });
            let mv = chosen_move.expect("a node with a distance always has a following child");
            line.push(mv);
            board = chosen_child.expect("chosen move has a child board");
            distance = chosen_value;
            is_alpha = !is_alpha;
        }
        Some(line)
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
    pub fn best_moves_with_progress(
        &self,
        mut on_progress: impl FnMut(ProgressEvent),
    ) -> Option<(usize, Vec<Move>)> {
        let mut cache = Memo::default();
        let root_distance =
            self.search_distance_with_progress(&mut cache, Some(&mut on_progress))?;
        let mut best = Vec::new();
        let root = self.board.clone();
        root.generate_moves(|moves| {
            for mv in moves {
                let mut child = root.clone();
                child.play_unchecked(mv);
                let memoised = cache
                    .get(&child.hash())
                    .and_then(|entry| entry.exact)
                    .map(|exact| exact as usize);
                let value = match memoised {
                    Some(v) => Some(v),
                    None => self.eval_node(&child, false, root_distance - 1, &mut cache),
                };
                if value == Some(root_distance - 1) {
                    best.push(mv);
                }
            }
            false
        });
        Some((root_distance, best))
    }

    /// Streams every forced-mate line available to the side to move within
    /// `max_ply`, calling `f` once per line as it is found.
    ///
    /// Memory is `O(max_ply)` rather than `O(number of lines)`, which matters
    /// because the number of lines is exponential in the count of defender
    /// moves: every legal defence is its own line, so a mate in 12 already
    /// yields over two million. Deep mates cannot be held in memory at all,
    /// but they can be streamed.
    ///
    /// The slice passed to `f` is the line from the current position to mate,
    /// and is only valid for the duration of the call. Clone it to keep it.
    /// Lines are emitted in search order and are distinct by construction,
    /// since each is a different sequence of moves.
    ///
    /// `f` is never called if there is no forced mate within `max_ply`.
    pub fn for_each_solution(&self, mut f: impl FnMut(&[Move])) {
        let mut cache = Memo::default();
        let Some(target_depth) = self.search_distance(&mut cache) else {
            return;
        };
        let mut path = Vec::new();
        self.collect_solutions(
            &self.board,
            &mut path,
            &mut f,
            true,
            target_depth,
            &mut cache,
        );
    }

    /// Find every forced-mate line available to the side to move within
    /// `max_ply`.
    ///
    /// Returns all lines that force mate within the horizon. An empty
    /// `ChessLines` means no forced mate was found within that horizon.
    ///
    /// This holds every line in memory at once, so it is only suitable for
    /// shallow mates. Use [`Position::for_each_solution`] for anything deep;
    /// a mate in 12 produces over two million lines and a mate in 14 is beyond
    /// what any machine can store.
    pub fn get_solutions(&self) -> ChessLines {
        let mut lines = Vec::new();
        self.for_each_solution(|moves| lines.push(ChessMoves(Some(moves.to_vec()))));
        ChessLines(lines)
    }

    /// Walk every line that the mating side can force, using the values
    /// `eval_node` memoised, and collect them.
    ///
    /// `to_mate` is the current node's distance to mate. The mating side may
    /// only play a move that keeps that distance falling, so the line stays a
    /// fastest mate. The defender may play anything legal, and a defence that
    /// walks into a quicker mate yields a correspondingly shorter line.
    ///
    /// Only a mated defender terminates a solution line; a mated mating side
    /// does not. The search horizon at each node is what keys the memo, and it
    /// is distinct from `to_mate`, the distance to mate. Because `eval_node`
    /// returns on a mate without memoising it, the lookup falls back to reading
    /// the board; the child is a defender node exactly when the current node
    /// belongs to the mating side.
    ///
    /// `eval_node`'s alpha narrowing skips children that cannot improve the
    /// minimum, so their exact distance may be absent from the memo; on a miss
    /// this re-evaluates to recover it. The result is horizon-independent and
    /// bounded by the remaining depth.
    ///
    /// The mating side must pick a fastest mate. The defender is free, but a
    /// defender node of distance `to_mate` has every child at `<= to_mate - 1`
    /// by construction, so a larger value cannot belong to the line. With a
    /// hash-only memo the lookup is horizon-independent, so this bound must be
    /// explicit.
    fn collect_solutions<F: FnMut(&[Move])>(
        &self,
        board: &Board,
        path: &mut Vec<Move>,
        emit: &mut F,
        is_alpha: bool,
        to_mate: usize,
        cache: &mut Memo,
    ) {
        if board.status() == GameStatus::Won {
            if !is_alpha {
                emit(path);
            }
            return;
        }

        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);

                let child_value = cache
                    .get(&child.hash())
                    .and_then(|entry| entry.exact)
                    .map(|exact| exact as usize)
                    .or_else(|| self.eval_node(&child, !is_alpha, to_mate - 1, cache));

                let Some(child_value) = child_value else {
                    continue;
                };

                if is_alpha {
                    if child_value != to_mate - 1 {
                        continue;
                    }
                } else if child_value > to_mate - 1 {
                    continue;
                }

                path.push(mv);
                self.collect_solutions(&child, path, emit, !is_alpha, child_value, cache);
                path.pop();
            }
            false
        });
    }
}

impl Default for Position {
    fn default() -> Self {
        Self::with_board(Board::default(), DEFAULT_MAX_PLY)
    }
}

/// The two masks whose union contains every check-giving move for the side to
/// move.
///
/// A move is retained when its destination lies in `dests` or its source lies
/// in `sources`. The masks are deliberately a superset: omitting a checking
/// move loses a mate, while including a quiet move costs one wasted `status()`
/// test.
struct CheckMasks {
    dests: BitBoard,
    sources: BitBoard,
}

/// Computes a superset of the check-giving moves for the side to move.
///
/// `dests` holds every square from which the enemy king could be attacked:
/// knight moves, bishop and rook rays (which also cover a queen), and the
/// squares from which a pawn of the moving colour attacks the king. `sources`
/// holds moves taken wholesale: own pieces visible from the king along a ray,
/// own pawns on their seventh rank, the own king (for castling, where the rook
/// delivers the check), and own pawns that can capture en passant.
///
/// The two rules together are a superset even though `dests` uses the current
/// occupancy. If a slider moves to a square and checks along a ray that is
/// clear only after the move, the only piece whose departure the move can
/// account for is the mover itself. The mover therefore stood on that ray
/// between its destination and the king, so its source square was visible from
/// the king and is in `sources`. Such a move is taken wholesale even though
/// `dests` misses it, so no checking move escapes both rules. Using the empty
/// board would also be sound but would mark about 35 of 64 squares and erase
/// most of the saving.
fn check_masks(board: &Board) -> CheckMasks {
    let side = board.side_to_move();
    let king = board.king(!side);
    let occupied = board.occupied();

    let rays = get_bishop_moves(king, occupied) | get_rook_moves(king, occupied);
    let dests = get_knight_moves(king) | rays | get_pawn_attacks(king, !side);

    let own_pawns = board.colored_pieces(side, Piece::Pawn);
    let mut sources = rays & board.colors(side);
    sources |= own_pawns & Rank::Seventh.relative_to(side).bitboard();
    sources |= board.king(side).bitboard();
    if let Some(file) = board.en_passant() {
        let ep_square = Square::new(file, Rank::Sixth.relative_to(side));
        sources |= own_pawns & get_pawn_attacks(ep_square, !side);
    }

    CheckMasks { dests, sources }
}

/// Checks that masked generation finds the same mating moves as full
/// generation at a final mating ply.
///
/// The superset argument is the whole justification for skipping moves, and
/// arguments have been wrong in this project before. Running this at every
/// `remaining == 1` node with check-only generation enabled turns the proof
/// into a property checked across a wide sweep. The release path compiles this
/// out, so it costs nothing there.
#[cfg(debug_assertions)]
fn validate_check_gen(board: &Board) {
    fn delivers_mate(board: &Board, mv: Move) -> bool {
        let mut child = board.clone();
        child.play_unchecked(mv);
        matches!(child.status(), GameStatus::Won)
    }

    fn mating_moves(board: &Board, masks: Option<CheckMasks>) -> Vec<String> {
        let mut mates = Vec::new();
        match masks {
            None => board.generate_moves(|moves| {
                for mv in moves {
                    if delivers_mate(board, mv) {
                        mates.push(mv.to_string());
                    }
                }
                false
            }),
            Some(masks) => {
                board.generate_moves_for(masks.sources, |moves| {
                    for mv in moves {
                        if delivers_mate(board, mv) {
                            mates.push(mv.to_string());
                        }
                    }
                    false
                });
                board.generate_moves_for(!masks.sources, |mut moves| {
                    moves.to &= masks.dests;
                    for mv in moves {
                        if delivers_mate(board, mv) {
                            mates.push(mv.to_string());
                        }
                    }
                    false
                });
                false
            }
        };
        mates.sort();
        mates
    }

    let full = mating_moves(board, None);
    let masked = mating_moves(board, Some(check_masks(board)));
    assert_eq!(
        full, masked,
        "check-only generation changed the mating moves"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use cozy_chess::Move;

    /// A mate-in-2: `a5a7` forks the queen and king, the queen takes the
    /// rook, and `h6h8` mates.
    const MATE_IN_2_FEN: &str = "8/4k3/7R/R7/8/8/8/K7 w - - 0 1";

    /// A mate-in-4 with 93 lines and 93 distinct positions.
    const MATE_IN_4_FEN: &str = "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1";

    fn parse_pv(tokens: &str) -> Vec<Move> {
        tokens
            .split_whitespace()
            .map(|t| Move::from_str(t).unwrap())
            .collect()
    }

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

    /// Omitting shallow inserts must not change the answer: the skipped nodes
    /// are re-searched on the next miss, and the distance is still exact.
    #[test]
    fn min_cache_horizon_skips_inserts_without_changing_distance() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3).with_min_cache_horizon(3);
        assert_eq!(p.mate_distance(), Some(3));
        assert!(p.insert_skips.get() > 0);
        assert!(p.inserts.get() < p.misses.get());
    }

    #[test]
    fn verify_line_accepts_correct_line() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(p.verify_line(&parse_pv("a5a7 e7d8 h6h8")));
    }

    /// `a5b5` also forks, but the king escapes to `e8`, so the line is not a
    /// fastest mate: the mating side's first move must be `a5a7`.
    #[test]
    fn verify_line_rejects_non_fastest_mating_side_move() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(!p.verify_line(&parse_pv("a5b5 e7e8 h6h8")));
    }

    #[test]
    fn verify_line_rejects_illegal_move() {
        let p = Position::new(MATE_IN_2_FEN.to_string(), 3);
        assert!(!p.verify_line(&parse_pv("a5a5 e7d8 h6h8")));
    }

    /// A five-move line is longer than the three-ply horizon. Every move is
    /// legal, so only the length guard rejects it.
    #[test]
    fn verify_line_rejects_over_long_line() {
        let fen = "1r4k1/8/5PP1/K7/6NR/7B/1r6/7R w - - 0 1";
        let pv = crate::mate_finder::epd::resolve_pv(
            fen,
            &["g4h6", "g8h8", "h6f7", "h8g8", "h4h8"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
        )
        .expect("PV resolves to legal moves");
        assert_eq!(pv.len(), 5);
        let p = Position::new(fen.to_string(), 3);
        assert!(!p.verify_line(&pv));
    }

    #[test]
    fn solution_graph_merges_transpositions_for_mate_in_4() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let graph = p.solution_graph().expect("forced mate");
        assert_eq!(graph.nodes[0].distance, 7);
        assert_eq!(graph.nodes.len(), 93);
        let mut first_moves: Vec<String> = graph.nodes[0]
            .edges
            .iter()
            .map(|(mv, _)| mv.to_string())
            .collect();
        first_moves.sort();
        assert_eq!(first_moves, vec!["d4d5".to_string(), "g5f5".to_string()]);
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

    #[test]
    fn solution_graph_edges_decrease_distance() {
        let p = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let graph = p.solution_graph().expect("forced mate");
        for (index, node) in graph.nodes.iter().enumerate() {
            for &(_, child) in &node.edges {
                assert!(
                    graph.nodes[child as usize].distance < node.distance,
                    "edge {} -> {} does not decrease the distance",
                    index,
                    child
                );
            }
        }
    }

    #[test]
    fn solution_graph_for_mate_in_1_has_a_mate_leaf() {
        let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
        let p = Position::new(fen.to_string(), 1);
        let graph = p.solution_graph().expect("forced mate");
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.nodes[0].distance, 1);
        assert_eq!(graph.nodes[0].edges.len(), 1);
        let child = graph.nodes[0].edges[0].1 as usize;
        assert_eq!(graph.nodes[child].distance, 0);
        assert!(graph.nodes[child].edges.is_empty());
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

    /// FENs paired with a checking move that exercises the intended
    /// phenomenon: direct checks by knight, bishop, rook, queen and pawn, a
    /// discovered check by a rook and by a bishop, a knight and a queen
    /// promotion, castling where the rook checks, an en-passant capture that
    /// discovers a rank check, and a king move that discovers a check. The last
    /// two repeat the promotion and en-passant cases with Black to move, so the
    /// colour-relative ranks are exercised in both directions.
    const CHECKING_CASES: [(&str, &str); 14] = [
        ("4k3/8/8/8/4N3/8/8/K7 w - - 0 1", "e4d6"),
        ("4k3/8/8/8/6B1/8/8/K7 w - - 0 1", "g4h5"),
        ("4k3/8/8/8/8/8/8/R6K w - - 0 1", "a1a8"),
        ("4k3/8/8/8/8/8/8/Q6K w - - 0 1", "a1a8"),
        ("4k3/8/3P4/8/8/8/8/K7 w - - 0 1", "d6d7"),
        ("4k3/8/8/8/4N3/8/8/4R2K w - - 0 1", "e4c5"),
        ("7k/8/8/8/3N4/8/8/B6K w - - 0 1", "d4f5"),
        ("8/3P4/4k3/8/8/8/8/K7 w - - 0 1", "d7d8n"),
        ("8/3Pk3/8/8/8/8/8/K7 w - - 0 1", "d7d8q"),
        ("8/8/8/8/8/8/4QRb1/R3K2k w Q - 0 1", "e1c1"),
        ("8/8/8/R2pP2k/8/8/8/K7 w - d6 0 1", "e5d6"),
        ("4k3/8/8/8/4K3/8/8/4R3 w - - 0 1", "e4d4"),
        ("k7/8/8/8/8/8/3pK3/8 b - - 0 1", "d2d1q"),
        ("k7/8/8/8/r2Pp2K/8/8/8 b - d3 0 1", "e4d3"),
    ];

    /// A bare-kings position has no checking move, so the helper must report
    /// none.
    const NO_CHECK_FEN: &str = "4k3/8/8/8/8/8/8/4K3 w - - 0 1";

    /// Returns the legal checking moves in `fen` as UCI strings, asserting
    /// that `check_masks` retains every one of them.
    fn checking_moves(fen: &str) -> Vec<String> {
        let board: Board = fen.parse().expect("valid FEN");
        let masks = check_masks(&board);
        let mut checking = Vec::new();
        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play(mv);
                if !child.checkers().is_empty() {
                    assert!(
                        masks.sources.has(mv.from) || masks.dests.has(mv.to),
                        "{fen}: checking move {mv} escaped the masks"
                    );
                    checking.push(cozy_chess::util::display_uci_move(&board, mv).to_string());
                }
            }
            false
        });
        checking
    }

    #[test]
    fn check_masks_cover_every_checking_move() {
        for (fen, expected) in CHECKING_CASES {
            let checking = checking_moves(fen);
            assert!(
                checking.iter().any(|mv| mv == expected),
                "{fen}: expected checking move {expected}, found {checking:?}"
            );
        }
    }

    #[test]
    fn check_masks_are_harmless_without_a_check() {
        assert!(checking_moves(NO_CHECK_FEN).is_empty());
    }
}
