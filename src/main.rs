use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
//mod cmd;

/// Main function to be used with a UCI chess gui
fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "8/R7/4kPP1/3ppp2/3B1P2/1K1P1P2/8/8 w - - 0 1";
            let mut position = Position::new(fen.to_string(), 3);
            let mate_moves = position.analyse();
            println!("Mate moves: {:}", mate_moves);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
