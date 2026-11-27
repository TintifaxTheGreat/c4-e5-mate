use super::checks::check_masks;
use super::memo::{IdentityHasher, Memo};
use super::position::{Position, UNTRACKED_PLY};
use cozy_chess::{Board, GameStatus, Move};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

/// The DAG node index is keyed by Zobrist hash, so the identity hasher applies
/// for the same reason it does in the memo: the key is already uniformly
/// distributed across all 64 bits, and rehashing it is wasted work.
type NodeIndex = HashMap<u64, u32, BuildHasherDefault<IdentityHasher>>;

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

impl Position {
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
        let mut cache = self.memo_for();
        let root_distance = self.search_distance(&mut cache)?;
        let mut graph = SolutionGraph { nodes: Vec::new() };
        let mut index = NodeIndex::default();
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
        index: &mut NodeIndex,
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
        let mut walk = |moves: cozy_chess::PieceMoves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);
                if is_alpha && self.forced && child.checkers().is_empty() {
                    continue;
                }
                let child_value = cache
                    .get(child.hash())
                    .and_then(|entry| entry.exact)
                    .map(|exact| exact as usize)
                    .or_else(|| {
                        self.eval_node(&child, !is_alpha, distance - 1, cache, UNTRACKED_PLY)
                    });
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
        };

        if is_alpha && self.forced {
            let masks = check_masks(board);
            board.generate_moves_for(masks.sources, |moves| {
                walk(moves);
                false
            });
            board.generate_moves_for(!masks.sources, |mut moves| {
                moves.to &= masks.dests;
                walk(moves);
                false
            });
        } else {
            board.generate_moves(|moves| {
                walk(moves);
                false
            });
        }
        graph.nodes[node_index as usize].edges = edges;

        node_index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mate-in-4 with 93 lines and 93 distinct positions.
    const MATE_IN_4_FEN: &str = "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1";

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
}
