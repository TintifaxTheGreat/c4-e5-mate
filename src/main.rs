use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "8/3k4/8/3KR3/8/8/8/4B3 w - - 0 1";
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
