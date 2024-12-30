use c4_e5_mate::mate_finder::position::Position;
use log::{info, LevelFilter};
use std::time;

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            let fen = "3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - - 1 0"; // (!)
                                                                          // HARD: let fen = "6R1/1k1P4/p3PK2/7p/6p1/8/5r1P/8 w - - 3 42";
                                                                          // ????: let fen = "r1b3rk/p5qp/1p1p4/2pPpp2/1PP2n1b/PRN1BPn1/2Q3PP/1N1R1BK1 b - - 0 1";
            let time_start = time::Instant::now();
            let mut position = Position::new(fen.to_string(), 5);

            position.analyse_2();
            //position.analyse();
            let mate_moves = position.get_solutions();
            let elapsed = time_start.elapsed();
            println!("Mate moves:\n{:}", mate_moves);
            println!("Elapsed time: {:?}", elapsed);
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
