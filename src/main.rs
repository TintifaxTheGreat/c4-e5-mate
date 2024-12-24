use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
//mod cmd;

/// Main function to be used with a UCI chess gui
fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1";
            let mut position = Position::new(fen.to_string(), 2);
            let (mate_move, depth) = position.analyse().unwrap();
            println!(
                "Found mate move: {:?} in {} moves",
                mate_move.to_string(),
                depth
            );
        }

        Err(_) => panic!("Can't open logfile."),
    }
}
