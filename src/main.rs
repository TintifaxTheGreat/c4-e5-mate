//! Binary entry point: sets up file logging, then finds and prints the
//! forced-mate lines for a hard-coded test position.

use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "2rr1k2/5pp1/p2bp3/1p1B4/1PnP2Pq/P1B2P2/2Q1N1P1/R3R1K1 b - - 0 1";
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
