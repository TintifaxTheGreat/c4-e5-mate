use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "r2qr1k1/1p3pP1/p2p1np1/2pPp1B1/2PnP1b1/2N2p2/PP1Q4/2KR1BNR w - - 0 1";
            let time_start = time::Instant::now();
            let mut position = Position::new(fen.to_string(), 7);

            position.analyse();
            let mate_moves = position.get_solutions();
            let elapsed = time_start.elapsed();
            println!("Elapsed time: {:?}", elapsed);
            println!("Mate moves:\n{:}", mate_moves);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
