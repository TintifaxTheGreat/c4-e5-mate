use chess::ChessMove;
use std::fmt::Display;

#[derive(PartialEq, Debug)]
pub struct ChessMoves(pub Option<Vec<ChessMove>>); // TODO consider move to test module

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
