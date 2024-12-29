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
    "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1;1;d6f7",
    "8/8/8/8/1b6/1k6/8/KB6 b - - 0 1;1;b4c3",
    "8/4k3/7R/R7/8/8/8/K7 w - - 0 1;3;a5a7, e7d8, h6h8\na5a7, e7e8, h6h8\na5a7, e7f8, h6h8",
    "7k/8/6K1/6R1/8/8/8/8 w - - 0 1;3;g5a5, h8g8, a5a8\ng5b5, h8g8, b5b8\ng5c5, h8g8, c5c8\ng5d5, h8g8, d5d8\ng5e5, h8g8, e5e8\ng6f7, h8h7, g5h5",
    "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1;3;h6h7, h8h7, a5h5",
    "rn1r2k1/1pq2p1p/p2p1bpB/3P4/P3Q3/2PB4/5PPP/2R1R1K1 w - - 0 1;3;e4e8, d8e8, e1e8",
    "8/6pr/6Pk/pN5P/7K/8/8/8 w - - 0 1;3;b5d4, a5a4, d4f5\nb5d4, h7h8, d4f5\nb5d6, a5a4, d6f7\nb5d6, h7h8, d6f7",
    "8/1N2N3/2r5/3qp2R/QP2kp1K/5R2/6B1/6B1 w - - 0 1;3;a4a8, c6a6, b7c5\na4a8, c6b6, b7c5\na4a8, c6c1, b7d6\na4a8, c6c2, b7d6\na4a8, c6c3, b7d6\na4a8, c6c4, b7d6\na4a8, c6c5, b7c5\na4a8, c6c5, b7d6\na4a8, c6c7, b7d6\na4a8, c6c8, b7d6\na4a8, c6d6, b7c5\na4a8, c6d6, b7d6\na4a8, c6e6, b7c5\na4a8, c6f6, b7c5\na4a8, c6g6, b7c5\na4a8, c6h6, b7c5\na4a8, d5a2, b7c5\na4a8, d5a2, b7d6\na4a8, d5a5, b7d6\na4a8, d5b3, b7c5\na4a8, d5b3, b7d6\na4a8, d5b5, b7d6\na4a8, d5c4, b7d6\na4a8, d5c5, b7c5\na4a8, d5d1, b7c5\na4a8, d5d2, b7c5\na4a8, d5d3, b7c5\na4a8, d5d4, f3e3\na4a8, d5d6, b7d6\na4a8, d5d7, b7c5\na4a8, d5d8, b7c5\na4a8, d5e6, b7c5\na4a8, d5f7, b7c5\na4a8, d5f7, b7d6\na4a8, d5g8, b7c5\na4a8, d5g8, b7d6",
    "Q7/5p2/5P1p/5PPN/6Pk/4N1Rp/7P/6K1 w - - 0 1;5;a8h1, h4g5, e3g2, h3g2, h2h4\na8h1, h6g5, h1g2, h3g2, e3g2",
    "3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - - 1 0;5;c3e5, d6c5, e1c1, a2c4, b2b4\nc3e5, d6c5, e1c1, e6c4, b2b4",
];

#[test_case(0)]
#[test_case(1)]
#[test_case(2)]
#[test_case(3)]
#[test_case(4)]
#[test_case(5)]
#[test_case(6)]
#[test_case(7)]
#[test_case(8)]
#[test_case(9)]
fn test_mate_position(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), str[1].parse().unwrap());
    p.analyse();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[2].to_string());
}
