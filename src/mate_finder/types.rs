use chess::ChessMove;
use std::fmt::Display;

#[derive(PartialEq, Debug, Clone)]
pub struct Solution(pub Option<Vec<ChessMove>>); // TODO consider move to test module

impl Display for Solution {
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
pub struct Solutions(pub Vec<Solution>);

impl Display for Solutions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            self.0
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<String>>()
                .join(" \n")
        )
    }
}
