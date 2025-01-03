use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "B7/1N6/2r5/Q7/2k5/4P3/2K5/8 w - - 0 1";
            let time_start = time::Instant::now();
            let mut position = Position::new(fen.to_string(), 7);

            position.analyse();
            let mate_moves = position.get_solutions();
            let elapsed = time_start.elapsed();
            println!("Mate moves:\n{:}", mate_moves);
            println!("Elapsed time: {:?}", elapsed);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
