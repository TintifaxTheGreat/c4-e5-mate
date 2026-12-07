/// Argument parsing and the option types shared by the `--fen` and `--epd`
/// modes.
pub mod args;
/// CLI front end with `--fen` and `--epd` input modes.
pub mod cli;
/// Tunables and limits for the CLI and UCI front ends.
pub(crate) mod constants;
/// In-place progress bar for the iterative-deepening search, drawn on stderr.
pub mod progress;
/// The `--epd` mode: run the mate-track verification loop over EPD records.
pub mod run_epd;
/// The `--fen` mode: solve one position and write the solution.
pub mod run_fen;
/// UCI connector for GUI integration.
pub mod uci;
