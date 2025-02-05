use cozy_chess::Move;
use std::fmt::Display;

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

#[derive(PartialEq, Debug, Clone)]
pub struct ChessLines(pub Vec<ChessMoves>);

impl Display for ChessLines {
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

pub struct Helper {}

impl Helper {
    pub fn print_moves(moves: &[Move]) -> String {
        let mut rmoves = moves.to_owned();
        rmoves.reverse();
        rmoves
            .iter()
            .map(|m| m.to_string())
            .collect::<Vec<String>>()
            .join(", ")
    }
}
