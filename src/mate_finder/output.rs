//! Writers for the three solution output formats.
//!
//! Each writer takes an `impl std::io::Write`; the caller owns the
//! destination. `lines` streams via `for_each_solution`; `pgn` walks the
//! tree with one shared memo; only `dot` merges transpositions.

use crate::mate_finder::constants::UNTRACKED_PLY;
use crate::mate_finder::graph::SolutionGraph;
use crate::mate_finder::memo::Memo;
use crate::mate_finder::position::Position;
use crate::mate_finder::types::{ChessLines, ChessMoves};
#[cfg(test)]
use cozy_chess::GameStatus;
use cozy_chess::util::display_san_move;
#[cfg(test)]
use cozy_chess::util::parse_san_move;
use cozy_chess::{Board, Color, Move};
use std::io::Write;
#[cfg(test)]
use std::str::FromStr;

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
/// Annotation Variation), matching `collect_solutions`'s edge rules
/// exactly. One shared memo is threaded through the walk so no position
/// is searched twice; memory grows with positions visited, unlike `lines`
/// (flat) or `dot` (merges transpositions, the format for deep mates).
pub fn write_pgn<W: Write>(pos: &Position, out: &mut W) -> std::io::Result<()> {
    let fen = pos.board.to_string();
    writeln!(out, "[Event \"?\"]")?;
    writeln!(out, "[Site \"?\"]")?;
    writeln!(out, "[Date \"????.??.??\"]")?;
    writeln!(out, "[Round \"?\"]")?;
    writeln!(out, "[White \"?\"]")?;
    writeln!(out, "[Black \"?\"]")?;
    writeln!(out, "[Result \"*\"]")?;
    writeln!(out, "[FEN \"{}\"]", fen)?;
    writeln!(out, "[SetUp \"1\"]")?;
    writeln!(out)?;
    let cache = pos.memo_for();
    if let Some(root_distance) = pos.search_distance(&cache) {
        write_pgn_tree(pos, out, &pos.board, 0, root_distance, &cache)?;
        write!(out, " ")?;
    }
    writeln!(out, "*")
}

/// Recursively writes the PGN movetext for the subtree rooted at `board`.
/// `ply` is this subtree's first move's 0-based index (even = mating
/// side). `to_mate` is the node's distance, already known to the caller;
/// `cache` is the shared memo, so `pos.eval_node` only searches on a miss.
fn write_pgn_tree<W: Write>(
    pos: &Position,
    out: &mut W,
    board: &Board,
    ply: u32,
    to_mate: usize,
    cache: &Memo,
) -> std::io::Result<()> {
    let is_alpha = ply % 2 == 0;
    let move_num = board.fullmove_number();
    let white_to_move = board.side_to_move() == Color::White;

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
        let child_value = pos.eval_node(&child, !is_alpha, to_mate - 1, cache, UNTRACKED_PLY);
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
        if white_to_move {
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
            write_pgn_tree(pos, out, child, ply + 1, *value, cache)?;
        }
        write!(out, ")")?;
    }

    if main_value > 0 {
        write!(out, " ")?;
        write_pgn_tree(pos, out, main_child, ply + 1, main_value, cache)?;
    }
    Ok(())
}

/// Writes the solution DAG in Graphviz DOT format: one node per distinct
/// position (labelled with distance to mate), one edge per move (labelled
/// in SAN). The only writer that merges transpositions, so it stays
/// tractable for deep mates where the line count is exponential.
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

/// Recovers the set of lines encoded in a PGN RAV movetext, by walking the
/// tree and parsing each SAN token. A RAV rewinds to before the move it
/// follows, then appends; nesting works because `)` restores the state
/// captured on the matching `(`. Every leaf is a mate by construction.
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
