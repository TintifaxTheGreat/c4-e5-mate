extern crate c4_e5_mate;

use c4_e5_mate::mate_finder::position::Position;
use log::LevelFilter;
use test_case::test_case;

const LOG_LOCATION: &str = "c4-e5-mate.log";

#[cfg(test)]
#[ctor::ctor]
fn init() {
    simple_logging::log_to_file(LOG_LOCATION, LevelFilter::Info)
        .expect("Logfile cannot be opened.");
}
static TEST_RESOURCE: &[&str] = &[
    "8/3p4/7k/8/8/P3pp2/4p3/4K3 b - - 0 1;d7d5, a3a4, d5d4, a4a5, d4d3, a5a6, d3d2\nd7d5, a3a4, d5d4, a4a5, d4d3, a5a6, f3f2",
    "7k/8/5N1P/8/2p5/2N5/8/3K3R w - - 0 1;c3b1, c4c3, d1e2, c3c2, h1c1, c2b1b, c1c8\nc3b1, c4c3, d1e2, c3c2, h1c1, c2b1n, c1c8\nc3b1, c4c3, d1e2, c3c2, h1c1, c2b1q, c1c8\nc3b1, c4c3, d1e2, c3c2, h1c1, c2b1r, c1c8",
    "8/4p3/1B6/2N5/2k5/1R4K1/8/7B w - - 0 1;g3g4, c4d4, b3d3, d4c4, h1d5, c4b4, d3b3\ng3g4, c4d4, b3d3, d4c4, h1d5, c4b5, d3b3\ng3g4, c4d4, b3d3, d4e5, g4g5, e7e6, b6c7\ng3g4, c4d4, b3d3, d4e5, g4g5, e7e6, c5d7\ng3g4, e7e5, g4f5, c4d4, c5b7, d4c4, b7a5\ng3g4, e7e5, g4f5, e5e4, f5e5, e4e3, h1d5\ng3g4, e7e6, h1c6, c4d4, c5e4, d4c4, e4d2\ng3g4, e7e6, h1c6, c4d4, c5e4, d4e5, b3b5\ng3g4, e7e6, h1c6, e6e5, c6b5, c4d4, b3d3\ng3g4, e7e6, h1c6, e6e5, c6b5, c4d5, b3d3",
    "8/3k4/8/3KR3/8/8/8/4B3 w - - 0 1;e1a5, d7c8, d5c6, c8b8, a5b6, b8a8, e5e8\ne1a5, d7c8, d5c6, c8b8, a5b6, b8c8, e5e8\ne1a5, d7c8, d5c6, c8b8, a5c7, b8a7, e5a5\ne1a5, d7c8, d5c6, c8b8, a5c7, b8a8, e5a5\ne1a5, d7c8, d5c6, c8b8, a5c7, b8c8, e5e8",
    "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1;d4d5, e7e8, g5f6, e8f8, d5a8\nd4d5, e7e8, g5f6, e8f8, d5d8\nd4d5, e7e8, g5f6, e8f8, d5f7\nd4d5, e7f8, d5d7, f8g8, g5f6, g8f8, d7c8\nd4d5, e7f8, d5d7, f8g8, g5f6, g8f8, d7d8\nd4d5, e7f8, d5d7, f8g8, g5f6, g8f8, d7f7\nd4d5, e7f8, d5d7, f8g8, g5f6, g8h8, d7g7\nd4d5, e7f8, d5d7, f8g8, g5g6, g8f8, d7d8\nd4d5, e7f8, d5d7, f8g8, g5g6, g8f8, d7f7\nd4d5, e7f8, d5d7, f8g8, g5g6, g8h8, d7c8\nd4d5, e7f8, d5d7, f8g8, g5g6, g8h8, d7d8\nd4d5, e7f8, d5d7, f8g8, g5g6, g8h8, d7e8\nd4d5, e7f8, d5d7, f8g8, g5g6, g8h8, d7g7\nd4d5, e7f8, d5d7, f8g8, g5g6, g8h8, d7h7\nd4d5, e7f8, g5f6, f8e8, d5d1, e8f8, d1d8\nd4d5, e7f8, g5f6, f8e8, d5d2, e8f8, d2d8\nd4d5, e7f8, g5f6, f8e8, d5d3, e8f8, d3d8\nd4d5, e7f8, g5f6, f8e8, d5d4, e8f8, d4d8\ng5f5, e7e8, f5e6, e8f8, d4h8\ng5f5, e7e8, f5f6, e8f8, d4d8\ng5f5, e7f7, d4a7, f7e8, f5e6, e8d8, a7b8\ng5f5, e7f7, d4a7, f7e8, f5e6, e8d8, a7d7\ng5f5, e7f7, d4a7, f7e8, f5e6, e8f8, a7f7\ng5f5, e7f7, d4a7, f7f8, f5f6, f8e8, a7e7\ng5f5, e7f7, d4a7, f7f8, f5f6, f8g8, a7g7\ng5f5, e7f7, d4a7, f7g8, f5f6, g8f8, a7a8\ng5f5, e7f7, d4a7, f7g8, f5f6, g8f8, a7b8\ng5f5, e7f7, d4a7, f7g8, f5f6, g8f8, a7f7\ng5f5, e7f7, d4a7, f7g8, f5f6, g8h8, a7g7\ng5f5, e7f7, d4a7, f7g8, f5g6, g8f8, a7f7\ng5f5, e7f7, d4a7, f7g8, f5g6, g8h8, a7a8\ng5f5, e7f7, d4a7, f7g8, f5g6, g8h8, a7b8\ng5f5, e7f7, d4a7, f7g8, f5g6, g8h8, a7g7\ng5f5, e7f7, d4a7, f7g8, f5g6, g8h8, a7h7\ng5f5, e7f7, d4d7, f7f8, f5f6, f8g8, d7g7\ng5f5, e7f7, d4d7, f7f8, f5g6, f8g8, d7c8\ng5f5, e7f7, d4d7, f7f8, f5g6, f8g8, d7d8\ng5f5, e7f7, d4d7, f7f8, f5g6, f8g8, d7e8\ng5f5, e7f7, d4d7, f7f8, f5g6, f8g8, d7g7\ng5f5, e7f7, d4d7, f7g8, f5f6, g8f8, d7c8\ng5f5, e7f7, d4d7, f7g8, f5f6, g8f8, d7d8\ng5f5, e7f7, d4d7, f7g8, f5f6, g8f8, d7f7\ng5f5, e7f7, d4d7, f7g8, f5f6, g8h8, d7g7\ng5f5, e7f7, d4d7, f7g8, f5g6, g8f8, d7d8\ng5f5, e7f7, d4d7, f7g8, f5g6, g8f8, d7f7\ng5f5, e7f7, d4d7, f7g8, f5g6, g8h8, d7c8\ng5f5, e7f7, d4d7, f7g8, f5g6, g8h8, d7d8\ng5f5, e7f7, d4d7, f7g8, f5g6, g8h8, d7e8\ng5f5, e7f7, d4d7, f7g8, f5g6, g8h8, d7g7\ng5f5, e7f7, d4d7, f7g8, f5g6, g8h8, d7h7\ng5f5, e7f8, d4a7, f8e8, f5e6, e8d8, a7b8\ng5f5, e7f8, d4a7, f8e8, f5e6, e8d8, a7d7\ng5f5, e7f8, d4a7, f8e8, f5e6, e8f8, a7f7\ng5f5, e7f8, d4a7, f8g8, f5f6, g8f8, a7a8\ng5f5, e7f8, d4a7, f8g8, f5f6, g8f8, a7b8\ng5f5, e7f8, d4a7, f8g8, f5f6, g8f8, a7f7\ng5f5, e7f8, d4a7, f8g8, f5f6, g8h8, a7g7\ng5f5, e7f8, d4a7, f8g8, f5g6, g8f8, a7f7\ng5f5, e7f8, d4a7, f8g8, f5g6, g8h8, a7a8\ng5f5, e7f8, d4a7, f8g8, f5g6, g8h8, a7b8\ng5f5, e7f8, d4a7, f8g8, f5g6, g8h8, a7g7\ng5f5, e7f8, d4a7, f8g8, f5g6, g8h8, a7h7\ng5f5, e7f8, d4d7, f8g8, f5f6, g8f8, d7c8\ng5f5, e7f8, d4d7, f8g8, f5f6, g8f8, d7d8\ng5f5, e7f8, d4d7, f8g8, f5f6, g8f8, d7f7\ng5f5, e7f8, d4d7, f8g8, f5f6, g8h8, d7g7\ng5f5, e7f8, d4d7, f8g8, f5g6, g8f8, d7d8\ng5f5, e7f8, d4d7, f8g8, f5g6, g8f8, d7f7\ng5f5, e7f8, d4d7, f8g8, f5g6, g8h8, d7c8\ng5f5, e7f8, d4d7, f8g8, f5g6, g8h8, d7d8\ng5f5, e7f8, d4d7, f8g8, f5g6, g8h8, d7e8\ng5f5, e7f8, d4d7, f8g8, f5g6, g8h8, d7g7\ng5f5, e7f8, d4d7, f8g8, f5g6, g8h8, d7h7\ng5f5, e7f8, f5f6, f8e8, d4d1, e8f8, d1d8\ng5f5, e7f8, f5f6, f8e8, d4d2, e8f8, d2d8\ng5f5, e7f8, f5f6, f8e8, d4d3, e8f8, d3d8\ng5f5, e7f8, f5f6, f8e8, d4d5, e8f8, d5a8\ng5f5, e7f8, f5f6, f8e8, d4d5, e8f8, d5d8\ng5f5, e7f8, f5f6, f8e8, d4d5, e8f8, d5f7\ng5f5, e7f8, f5f6, f8e8, f6e6, e8f8, d4h8\ng5f5, e7f8, f5f6, f8g8, d4a7, g8f8, a7a8\ng5f5, e7f8, f5f6, f8g8, d4a7, g8f8, a7b8\ng5f5, e7f8, f5f6, f8g8, d4a7, g8f8, a7f7\ng5f5, e7f8, f5f6, f8g8, d4a7, g8h8, a7g7\ng5f5, e7f8, f5f6, f8g8, d4d7, g8f8, d7c8\ng5f5, e7f8, f5f6, f8g8, d4d7, g8f8, d7d8\ng5f5, e7f8, f5f6, f8g8, d4d7, g8f8, d7f7\ng5f5, e7f8, f5f6, f8g8, d4d7, g8h8, d7g7\ng5f5, e7f8, f5f6, f8g8, d4g4, g8f8, g4c8\ng5f5, e7f8, f5f6, f8g8, d4g4, g8h7, g4g7\ng5f5, e7f8, f5f6, f8g8, d4g4, g8h8, g4g7\ng5f5, e7f8, f5f6, f8g8, d4h4, g8f8, h4h8\ng5f5, e7f8, f5f6, f8g8, f6g6, g8f8, d4d8",
    //"B7/1N6/2r5/Q7/2k5/4P3/2K5/8 w - - 0 1;???", TODO test case is working, but there are many combinations.
    //"3q1rk1/4bp1p/1n2P2Q/1p1p1p2/6r1/Pp2R2N/1B1P2PP/7K w - - 0 1 bm h3g5", TODO too long to solve
];

#[test_case(0)]
#[test_case(1)]
#[test_case(2)]
#[test_case(3)]
#[test_case(4)]

fn test_mate_in_4(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), 7);
    p.analyse();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[1].to_string());
}
