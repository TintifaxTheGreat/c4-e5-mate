//! Binary entry point: sets up file logging, then finds and prints the
//! forced-mate lines for a hard-coded test position.

use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "1q6/1q6/1q6/1q6/1q6/k7/1qQQQQQQ/1K1BB3 w - - 0 1";
            let time_start = time::Instant::now();
            let position = Position::new(fen.to_string(), 11);

            let mate_moves = position.get_solutions();
            let elapsed = time_start.elapsed();
            println!("Elapsed time: {:?}", elapsed);
            println!("Mate moves:\n{:}", mate_moves);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
