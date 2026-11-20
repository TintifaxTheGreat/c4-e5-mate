//! Types describing lines of play produced by the mate search.

use cozy_chess::Move;
use std::fmt::Display;

/// A single line of play, as a sequence of moves.
///
/// `Some(moves)` holds the moves of a forced-mate line, in order from the
/// first move of the line to the mating move. `None` means no line was found.
#[derive(PartialEq, Debug, Clone, Eq, Hash)]
pub struct ChessMoves(pub Option<Vec<Move>>);

impl Display for ChessMoves {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(moves) => write!(
                f,
                "{}",
                moves
                    .iter()
                    .map(|m| m.to_string())
                    .collect::<Vec<String>>()
                    .join(", ")
            ),
            None => write!(f, "No moves"),
        }
    }
}

/// A set of lines of play.
#[derive(PartialEq, Debug, Clone)]
pub struct ChessLines(pub Vec<ChessMoves>);

impl Display for ChessLines {
    /// Renders the lines, one per line of output.
    ///
    /// The lines are sorted before being joined with newlines, which makes the
    /// rendering deterministic regardless of the order in which the search
    /// collected them.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut converted_items = self
            .0
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<String>>();
        converted_items.sort();
        write!(f, "{}", converted_items.join("\n"))
    }
}
