//! Binary entry point: sets up file logging, then finds and prints the
//! forced-mate lines for a hard-coded test position.

use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "8/4p3/1B6/2N5/2k5/1R4K1/8/7B w - - 0 1";
            let time_start = time::Instant::now();
            let position = Position::new(fen.to_string(), 15);

            let mate_moves = position.get_solutions();
            let elapsed = time_start.elapsed();
            println!("Elapsed time: {:?}", elapsed);
            println!("Mate moves:\n{:}", mate_moves);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
