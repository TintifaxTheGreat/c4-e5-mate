use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};

/// Main function to be used with a UCI chess gui
fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            //let fen = "Q7/5p2/5P1p/5PPN/6Pk/4N1Rp/7P/6K1 w - - 0 1";
            //let fen = "8/4P1K1/4k3/Q3N3/8/2P5/5B2/8 w - - 0 1";
            let fen = "8/1N2N3/2r5/3qp2R/QP2kp1K/5R2/6B1/6B1 w - - 0 1";
            let mut position = Position::new(fen.to_string(), 3);
            position.analyse();
            let mate_moves = position.get_solutions();
            println!("Mate moves:\n{:}", mate_moves);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
