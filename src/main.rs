use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            //let fen = "r1b3rk/p5qp/1p1p4/2pPpp2/1PP2n1b/PRN1BPn1/2Q3PP/1N1R1BK1 b - - 0 1"; // killed
            // let fen = "2Q5/k7/8/8/KP6/8/8/8 w - - 0 1"; // poroblem
            // let fen = "2Q5/8/1k6/8/1P6/1K6/8/8 w - - 2 2"; // problem
            let fen = "8/3Q4/k7/8/1P6/1K6/8/8 w - - 4 3";
            let time_start = time::Instant::now();
            let mut position = Position::new(fen.to_string(), 3);

            position.analyse();
            let mate_moves = position.get_solutions();
            let elapsed = time_start.elapsed();
            println!("Mate moves:\n{:}", mate_moves);
            println!("Elapsed time: {:?}", elapsed);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
