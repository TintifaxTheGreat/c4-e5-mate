/// Constants used across the mate finder.
pub mod constants;

/// The line-of-play types returned by the search.
pub mod types;

/// The `Position` type and its forced-mate search.
pub mod position;

/// FEN normalisation: pads missing trailing fields into the six-field form.
pub mod fen;

/// Lenient EPD parser for mate-track style files.
pub mod epd;

/// Writers for the three solution output formats.
pub mod output;
