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
    //"B7/1N6/2r5/Q7/2k5/4P3/2K5/8 w - - 0 1;???", TODO test case is working, but there are many combinations.
    //"3q1rk1/4bp1p/1n2P2Q/1p1p1p2/6r1/Pp2R2N/1B1P2PP/7K w - - 0 1 bm h3g5", TODO too long to solve
];

static TEST_RESOURCE_NOT_EMPTY: &[&str] = &["8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1"];

#[test_case(0)]
#[test_case(1)]
#[test_case(2)]
#[test_case(3)]

fn test_mate_in_4(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), 7);
    p.analyse();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[1].to_string());
}

#[test_case(0)]
fn test_mate_in_4_not_empty(i: usize) {
    let mut p = Position::new(TEST_RESOURCE_NOT_EMPTY[i].to_string(), 7);
    p.analyse();
    let r = p.get_solutions();
    assert!(!r.to_string().is_empty());
}
