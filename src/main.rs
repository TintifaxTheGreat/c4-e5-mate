use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};

/// Main function to be used with a UCI chess gui
fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            // let fen = "n2Bqk2/5p1p/Q4KP1/p7/8/8/8/8 w - - 0 1";
            let fen = "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1";
            let mut position = Position::new(fen.to_string(), 3);
            position.analyse();
            let mate_moves = position.get_solutions();
            println!("Mate moves:\n{:}", mate_moves);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
