use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            //let fen = "r1b3rk/p5qp/1p1p4/2pPpp2/1PP2n1b/PRN1BPn1/2Q3PP/1N1R1BK1 b - - 0 1"; // killed
            let fen = "B7/1N6/2r5/Q7/2k5/4P3/2K5/8 w - - 0 1"; // Mate in 4, simple
            let time_start = time::Instant::now();
            let mut position = Position::new(fen.to_string(), 5);

            position.analyse_2();
            let mate_moves = position.get_solutions();
            let elapsed = time_start.elapsed();
            println!("Mate moves:\n{:}", mate_moves);
            println!("Elapsed time: {:?}", elapsed);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
