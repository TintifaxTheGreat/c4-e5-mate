use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};

/// Main function to be used with a UCI chess gui
fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            //let fen = "8/4p3/1B6/2N5/2k5/1R4K1/8/7B w - - 0 1";
            let fen = "3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - - 1 0";
            let mut position = Position::new(fen.to_string(), 5);
            position.analyse();
            let mate_moves = position.get_solutions();
            println!("Mate moves:\n{:}", mate_moves);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
