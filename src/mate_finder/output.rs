//! Writers for the three solution output formats.
//!
//! Each writer takes an `impl std::io::Write` so the library performs no file
//! I/O of its own; the caller owns the destination. The `lines` and `pgn`
//! writers build on `for_each_solution`, which streams and keeps memory flat;
//! only `dot` needs the DAG, because it is the only format that merges
//! transpositions.

use crate::mate_finder::position::{Position, SolutionGraph};
use crate::mate_finder::types::{ChessLines, ChessMoves};
use cozy_chess::util::display_san_move;
#[cfg(test)]
use cozy_chess::util::parse_san_move;
use cozy_chess::{Board, GameStatus, Move};
use hashbrown::HashMap;
use std::io::Write;
#[cfg(test)]
use std::str::FromStr;

/// One memo entry, mirroring the private `Entry` in `position.rs`.
///
/// The PGN writer needs its own copy because `Entry` is private. The fields
/// are identical: an exact distance that is horizon-independent, and a
/// failure bound that is only valid at or below the depth searched.
#[derive(Clone, Copy, Default)]
struct MemoEntry {
    exact: Option<u16>,
    failed_depth: u16,
}

/// Streams every forced-mate line as a flat list, one line per root-to-mate
/// path, byte-identical to `get_solutions().to_string()`.
///
/// The lines are collected and sorted before writing, matching the existing
/// `Display` implementation for `ChessLines`.
pub fn write_lines<W: Write>(pos: &Position, out: &mut W) -> std::io::Result<()> {
    let solutions = pos.get_solutions();
    write!(out, "{}", solutions)
}

/// Writes the complete solution tree as one PGN game using RAV (Recursive
/// Annotation Variation) for the alternatives.
///
/// PGN RAV is a tree format, so transpositions are not merged; the output is
/// the same size as the line list. The FEN and `SetUp "1"` tags are emitted
/// together, as PGN requires, and the result is `*` because a forced mate is
/// not a game result.
///
/// Only moves that lead to a forced mate are emitted, matching the line list.
/// At a mating-side node a move is kept only if the child's distance is
/// exactly one less; at a defender node a move is kept if the child has any
/// distance at all. The edge rules mirror `collect_solutions` exactly.
///
/// Moves are emitted in deterministic order: at each node the moves are sorted
/// by their UCI string, so the output is reproducible.
///
/// Memory differs from the `lines` writer. `lines` streams through
/// `for_each_solution` and keeps memory flat; this writer keeps one memo for the
/// whole walk, so memory grows with the number of positions the walk evaluates.
/// Output is unbounded in both cases. Only `dot` merges transpositions, so for
/// deep mates it is the format to use.
///
/// One memo is created here and threaded through the whole walk, so each
/// position is searched at most once. Creating a fresh memo per node would run
/// a complete iterative-deepening search for every node, which is unusable on a
/// deep mate.
pub fn write_pgn<W: Write>(pos: &Position, out: &mut W) -> std::io::Result<()> {
    let fen = pos.board.to_string();
    writeln!(out, "[FEN \"{}\"]", fen)?;
    writeln!(out, "[SetUp \"1\"]")?;
    writeln!(out, "[Result \"*\"]")?;
    writeln!(out)?;
    let mut cache = HashMap::<u64, MemoEntry>::new();
    if let Some(root_distance) = search_distance_public(pos, &pos.board, true, &mut cache) {
        write_pgn_tree(out, &pos.board, 0, root_distance, &mut cache)?;
        write!(out, " ")?;
    }
    writeln!(out, "*")
}

/// Recursively writes the PGN movetext for the subtree rooted at `board`.
///
/// `ply` is the 0-based ply index of the first move in this subtree. The
/// mating side plays on even plies (White in standard PGN numbering) and the
/// defender on odd plies.
///
/// `to_mate` is this node's distance, which the parent already knows because it
/// is the `child_value` the parent followed. `cache` is the single shared memo,
/// so no node is searched again; a child's distance is looked up and, on a
/// miss, recovered with one bounded `eval_node` call.
fn write_pgn_tree<W: Write>(
    out: &mut W,
    board: &Board,
    ply: u32,
    to_mate: usize,
    cache: &mut HashMap<u64, MemoEntry>,
) -> std::io::Result<()> {
    let is_alpha = ply.is_multiple_of(2);
    let move_num = ply / 2 + 1;

    let mut children: Vec<(String, Board, Move)> = Vec::new();
    board.generate_moves(|moves| {
        for mv in moves {
            let mut child = board.clone();
            child.play_unchecked(mv);
            let san = display_san_move(board, mv).to_string();
            children.push((san, child, mv));
        }
        false
    });
    children.sort_by_key(|a| a.2.to_string());

    let mut kept: Vec<(String, Board, usize)> = Vec::new();
    for (san, child, _mv) in children {
        let child_value = lookup_child_value(&child, !is_alpha, to_mate - 1, cache);
        let Some(child_value) = child_value else {
            continue;
        };
        let follow = if is_alpha {
            child_value == to_mate - 1
        } else {
            child_value < to_mate
        };
        if follow {
            kept.push((san, child, child_value));
        }
    }

    if kept.is_empty() {
        return Ok(());
    }

    let label = |san: &String| -> String {
        if is_alpha {
            format!("{}. {}", move_num, san)
        } else {
            format!("{}... {}", move_num, san)
        }
    };

    let (main_san, main_child, main_value) = (&kept[0].0, &kept[0].1, kept[0].2);
    write!(out, "{}", label(main_san))?;

    for (san, child, value) in kept.iter().skip(1) {
        write!(out, " (")?;
        write!(out, "{}", label(san))?;
        if *value > 0 {
            write!(out, " ")?;
            write_pgn_tree(out, child, ply + 1, *value, cache)?;
        }
        write!(out, ")")?;
    }

    if main_value > 0 {
        write!(out, " ")?;
        write_pgn_tree(out, main_child, ply + 1, main_value, cache)?;
    }
    Ok(())
}

/// Iteratively deepens from horizon 1 to `max_ply` in steps of 2, sharing
/// one memo, and returns the forced-mate distance in plies.
///
/// This is a public mirror of `Position::search_distance`, which is private.
/// The logic is identical: the first horizon that yields a value is the exact
/// minimum, because distances from an alpha root are odd and a shorter mate
/// needs less horizon.
fn search_distance_public(
    pos: &Position,
    board: &Board,
    is_alpha: bool,
    cache: &mut HashMap<u64, MemoEntry>,
) -> Option<usize> {
    for d in (1..=pos.max_ply).step_by(2) {
        if let Some(v) = eval_node_public(board, is_alpha, d, cache) {
            return Some(v);
        }
    }
    None
}

/// Evaluates a position to get its forced-mate distance in plies.
///
/// A public mirror of the private `Position::eval_node`. The logic is
/// identical: alpha takes the min over children, beta takes the max over
/// children only if all children force mate. The memo holds exact distances
/// and failure bounds.
fn eval_node_public(
    board: &Board,
    is_alpha: bool,
    remaining: usize,
    cache: &mut HashMap<u64, MemoEntry>,
) -> Option<usize> {
    match board.status() {
        GameStatus::Won => return if is_alpha { None } else { Some(0) },
        GameStatus::Drawn => return None,
        GameStatus::Ongoing => {}
    }

    if remaining == 0 {
        return None;
    }

    let key = board.hash();
    if let Some(entry) = cache.get(&key).copied() {
        if let Some(exact) = entry.exact {
            let exact = exact as usize;
            return if exact <= remaining {
                Some(exact)
            } else {
                None
            };
        }
        if entry.failed_depth as usize >= remaining {
            return None;
        }
    }

    let result: Option<usize> = if is_alpha {
        let mut min_d = usize::MAX;
        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);
                let horizon = if min_d == usize::MAX {
                    remaining - 1
                } else {
                    min_d.saturating_sub(1)
                };
                if let Some(d) = eval_node_public(&child, false, horizon, cache) {
                    if d < min_d {
                        min_d = d;
                    }
                }
            }
            false
        });
        if min_d == usize::MAX {
            None
        } else {
            Some(min_d + 1)
        }
    } else {
        let mut max_d = 0;
        let mut all_win = true;
        board.generate_moves(|moves| {
            for mv in moves {
                let mut child = board.clone();
                child.play_unchecked(mv);
                match eval_node_public(&child, true, remaining - 1, cache) {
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
            Some(max_d + 1)
        } else {
            None
        }
    };

    let entry = cache.entry(key).or_default();
    match result {
        Some(d) => entry.exact = Some(d.min(u16::MAX as usize) as u16),
        None => {
            let bound = remaining.min(u16::MAX as usize) as u16;
            entry.failed_depth = entry.failed_depth.max(bound);
        }
    }
    result
}

/// Looks up a child position's distance, mirroring the child-distance lookup
/// in `collect_solutions`.
///
/// The memo is consulted first, and on a miss the position is re-evaluated.
/// The re-evaluation is necessary because the horizon narrowing in
/// `eval_node` can leave some children's exact distances absent from the
/// memo.
fn lookup_child_value(
    child: &Board,
    is_alpha: bool,
    horizon: usize,
    cache: &mut HashMap<u64, MemoEntry>,
) -> Option<usize> {
    let key = child.hash();
    if let Some(entry) = cache.get(&key).copied() {
        if let Some(exact) = entry.exact {
            let exact = exact as usize;
            return if exact <= horizon { Some(exact) } else { None };
        }
        if entry.failed_depth as usize >= horizon {
            return None;
        }
    }
    eval_node_public(child, is_alpha, horizon, cache)
}

/// Writes the solution DAG in Graphviz DOT format.
///
/// One node per distinct position, labelled with its distance to mate. One
/// edge per move, labelled in SAN. This is the only writer that merges
/// transpositions, which is what makes it tractable for deep mates where the
/// line count is exponential in the number of defender moves.
///
/// The root position is node `0`. Mate positions (distance 0) are rendered
/// with a filled style.
pub fn write_dot<W: Write>(pos: &Position, out: &mut W) -> std::io::Result<()> {
    let graph = pos
        .solution_graph()
        .ok_or_else(|| std::io::Error::other("no forced mate"))?;
    write_dot_graph(out, &graph)
}

/// Writes a `SolutionGraph` to `out` in Graphviz DOT format.
///
/// Separated from `write_dot` so it can be tested directly without building a
/// position.
pub fn write_dot_graph<W: Write>(out: &mut W, graph: &SolutionGraph) -> std::io::Result<()> {
    writeln!(out, "digraph solution {{")?;
    writeln!(out, "  rankdir=LR;")?;
    writeln!(out, "  node [shape=box];")?;

    for (i, node) in graph.nodes.iter().enumerate() {
        if node.distance == 0 {
            writeln!(out, "  n{} [label=\"d=0\", style=filled];", i)?;
        } else {
            writeln!(out, "  n{} [label=\"d={}\"];", i, node.distance)?;
        }
    }

    for (i, node) in graph.nodes.iter().enumerate() {
        for &(mv, child) in &node.edges {
            writeln!(out, "  n{} -> n{} [label=\"{}\"];", i, child, mv)?;
        }
    }

    writeln!(out, "}}")
}

/// A saved parser state for a PGN RAV: the line so far, the board after it,
/// and the state before the last move, which is where a nested RAV rewinds to.
#[cfg(test)]
type PgnSnapshot = (Vec<Move>, Board, Option<(Vec<Move>, Board)>);

/// Recovers the set of lines encoded in a PGN RAV movetext by walking the
/// tree and parsing each SAN token with `parse_san_move`.
///
/// A RAV is an alternative to the move immediately preceding it, so `(` must
/// rewind to the position before that move rather than continuing from the
/// position after it. The whole line is saved and reassigned on both `(` and
/// `)`, because a variation rewinds first and then appends, which truncation
/// alone cannot undo. Nesting works because `)` restores the state captured on
/// the matching `(`, so the enclosing line continues from the right place.
///
/// Every leaf is a mate by construction: the writer only descends while a
/// distance remains. A line is therefore recorded only when the board is won.
///
/// The movetext is everything after the tag section and before the final
/// result marker. Returns `None` if any SAN token fails to parse.
#[cfg(test)]
fn parse_pgn_lines(fen: &str, movetext: &str) -> Option<ChessLines> {
    let mut board = Board::from_str(fen).ok()?;
    let mut lines: Vec<Vec<Move>> = Vec::new();
    let mut current: Vec<Move> = Vec::new();
    let mut stack: Vec<PgnSnapshot> = Vec::new();
    let mut prev: Option<(Vec<Move>, Board)> = None;

    for token in tokenize_pgn(movetext) {
        if token == "(" {
            stack.push((current.clone(), board.clone(), prev.clone()));
            let (prev_current, prev_board) = prev.clone()?;
            current = prev_current;
            board = prev_board;
            prev = None;
            continue;
        }

        if token == ")" {
            let (saved_current, saved_board, saved_prev) = stack.pop()?;
            current = saved_current;
            board = saved_board;
            prev = saved_prev;
            continue;
        }

        if token == "*" || token == "1-0" || token == "0-1" || token == "1/2-1/2" {
            continue;
        }

        if token.ends_with('.') {
            continue;
        }

        prev = Some((current.clone(), board.clone()));
        let mv = parse_san_move(&board, &token).ok()?;
        if !board.is_legal(mv) {
            return None;
        }
        board.play_unchecked(mv);
        current.push(mv);

        if board.status() == GameStatus::Won {
            lines.push(current.clone());
        }
    }

    Some(ChessLines(
        lines
            .into_iter()
            .map(|moves| ChessMoves(Some(moves)))
            .collect(),
    ))
}

/// Tokenizes a PGN movetext, splitting on whitespace and parentheses.
///
/// Parentheses are returned as separate tokens so the parser can distinguish
/// them from move tokens.
#[cfg(test)]
fn tokenize_pgn(movetext: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for c in movetext.chars() {
        if c == '(' || c == ')' {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            tokens.push(c.to_string());
        } else if c.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Enumerates every root-to-leaf path through a `SolutionGraph` and returns
/// them as a `ChessLines`.
///
/// The graph is acyclic because every edge goes to a node of strictly smaller
/// distance, so a simple DFS without a visited set is sufficient.
pub fn enumerate_graph_paths(graph: &SolutionGraph) -> ChessLines {
    let mut lines: Vec<Vec<Move>> = Vec::new();
    let mut path: Vec<Move> = Vec::new();
    enumerate_from(graph, 0, &mut path, &mut lines);
    ChessLines(
        lines
            .into_iter()
            .map(|moves| ChessMoves(Some(moves)))
            .collect(),
    )
}

fn enumerate_from(
    graph: &SolutionGraph,
    node: u32,
    path: &mut Vec<Move>,
    lines: &mut Vec<Vec<Move>>,
) {
    if graph.nodes[node as usize].edges.is_empty() {
        lines.push(path.clone());
        return;
    }
    for &(mv, child) in &graph.nodes[node as usize].edges {
        path.push(mv);
        enumerate_from(graph, child, path, lines);
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// K+Q mate in 4, 93 lines, 93 distinct positions.
    const MATE_IN_4_FEN: &str = "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1";

    /// Heavy middlegame mate in 4, 10,543 lines.
    const HEAVY_M4_FEN: &str = "3q1rk1/4bp1p/1n2P2Q/1p1p1p2/6r1/Pp2R2N/1B1P2PP/7K w - - 0 1";

    fn sorted_lines(lines: &ChessLines) -> Vec<Vec<Move>> {
        let mut v: Vec<Vec<Move>> = lines.0.iter().filter_map(|cm| cm.0.clone()).collect();
        v.sort_by(|a, b| {
            for (x, y) in a.iter().zip(b.iter()) {
                let cmp = x.to_string().cmp(&y.to_string());
                if cmp != std::cmp::Ordering::Equal {
                    return cmp;
                }
            }
            a.len().cmp(&b.len())
        });
        v
    }

    #[test]
    fn lines_output_matches_get_solutions() {
        let pos = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let mut buf = Vec::new();
        write_lines(&pos, &mut buf).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            pos.get_solutions().to_string()
        );
    }

    #[test]
    fn pgn_round_trip_matches_get_solutions_mate_in_4() {
        let pos = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let expected = pos.get_solutions();

        let mut buf = Vec::new();
        write_pgn(&pos, &mut buf).unwrap();
        let text = String::from_utf8(buf).unwrap();

        let movetext = text
            .split("\n\n")
            .nth(1)
            .expect("movetext section")
            .trim_end_matches('*')
            .trim();

        let recovered = parse_pgn_lines(MATE_IN_4_FEN, movetext).expect("parse failed");
        assert_eq!(sorted_lines(&recovered), sorted_lines(&expected));
    }

    #[test]
    fn pgn_round_trip_matches_get_solutions_heavy() {
        let pos = Position::new(HEAVY_M4_FEN.to_string(), 7);
        let expected = pos.get_solutions();

        let mut buf = Vec::new();
        write_pgn(&pos, &mut buf).unwrap();
        let text = String::from_utf8(buf).unwrap();

        let movetext = text
            .split("\n\n")
            .nth(1)
            .expect("movetext section")
            .trim_end_matches('*')
            .trim();

        let recovered = parse_pgn_lines(HEAVY_M4_FEN, movetext).expect("parse failed");
        assert_eq!(sorted_lines(&recovered), sorted_lines(&expected));
    }

    #[test]
    fn dot_paths_match_get_solutions_mate_in_4() {
        let pos = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let expected = pos.get_solutions();

        let graph = pos.solution_graph().expect("forced mate");
        let paths = enumerate_graph_paths(&graph);
        assert_eq!(sorted_lines(&paths), sorted_lines(&expected));
    }

    #[test]
    fn dot_paths_match_get_solutions_heavy() {
        let pos = Position::new(HEAVY_M4_FEN.to_string(), 7);
        let expected = pos.get_solutions();

        let graph = pos.solution_graph().expect("forced mate");
        let paths = enumerate_graph_paths(&graph);
        assert_eq!(sorted_lines(&paths), sorted_lines(&expected));
    }

    #[test]
    fn dot_output_is_valid_structure() {
        let pos = Position::new(MATE_IN_4_FEN.to_string(), 7);
        let mut buf = Vec::new();
        write_dot(&pos, &mut buf).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(text.starts_with("digraph solution {"));
        assert!(text.trim_end().ends_with('}'));
        assert!(text.contains("n0 [label=\"d=7\""));
    }
}
