/// Constants used across the mate finder.
pub mod constants;

/// The line-of-play types returned by the search.
pub mod types;

/// The transposition table shared by the forced-mate search.
pub mod memo;

/// Superset masks for check-giving moves at a final mating ply.
pub mod checks;

/// The solution DAG types and construction.
pub mod graph;

/// Line verification and enumeration over the forced-mate search.
pub mod lines;

/// The `Position` type and its forced-mate search.
pub mod position;

/// FEN normalisation: pads missing trailing fields into the six-field form.
pub mod fen;

/// Lenient EPD parser for mate-track style files.
pub mod epd;

/// Writers for the three solution output formats.
pub mod output;

/// The DFPN transposition table for proof/disproof numbers.
pub(crate) mod dfpn_memo;

/// Depth-first proof-number search (df-pn).
pub(crate) mod dfpn;
