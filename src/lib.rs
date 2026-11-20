//! `c4-e5-mate` is a chess mate finder built on the `cozy-chess` crate.
//!
//! Given a position as a FEN string and a maximum number of plies, it finds
//! every forced-mate line available to the side to move within that horizon.

/// Mate finder
pub mod mate_finder;
