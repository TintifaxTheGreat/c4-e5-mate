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
    "8/4k3/7R/R7/8/8/8/K7 w - - 0 1;a5a7, e7d8, h6h8\na5a7, e7e8, h6h8\na5a7, e7f8, h6h8",
    "7k/8/6K1/6R1/8/8/8/8 w - - 0 1;g5a5, h8g8, a5a8\ng5b5, h8g8, b5b8\ng5c5, h8g8, c5c8\ng5d5, h8g8, d5d8\ng5e5, h8g8, e5e8\ng6f7, h8h7, g5h5",
    "4r1rk/5K1b/7R/R7/8/8/8/8 w - - 0 1;h6h7, h8h7, a5h5",
    "rn1r2k1/1pq2p1p/p2p1bpB/3P4/P3Q3/2PB4/5PPP/2R1R1K1 w - - 0 1;e4e8, d8e8, e1e8",
    "8/6pr/6Pk/pN5P/7K/8/8/8 w - - 0 1;b5d4, a5a4, d4f5\nb5d4, h7h8, d4f5\nb5d6, a5a4, d6f5\nb5d6, a5a4, d6f7\nb5d6, h7h8, d6f5\nb5d6, h7h8, d6f7",
    "8/1N2N3/2r5/3qp2R/QP2kp1K/5R2/6B1/6B1 w - - 0 1;a4a8, c6a6, b7c5\na4a8, c6b6, b7c5\na4a8, c6c1, b7d6\na4a8, c6c2, b7d6\na4a8, c6c3, b7d6\na4a8, c6c4, b7d6\na4a8, c6c5, b7c5\na4a8, c6c5, b7d6\na4a8, c6c7, b7d6\na4a8, c6c8, b7d6\na4a8, c6d6, b7c5\na4a8, c6d6, b7d6\na4a8, c6e6, b7c5\na4a8, c6f6, b7c5\na4a8, c6g6, b7c5\na4a8, c6h6, b7c5\na4a8, d5a2, b7c5\na4a8, d5a2, b7d6\na4a8, d5a5, b7d6\na4a8, d5b3, b7c5\na4a8, d5b3, b7d6\na4a8, d5b5, b7d6\na4a8, d5c4, b7d6\na4a8, d5c5, b7c5\na4a8, d5d1, b7c5\na4a8, d5d2, b7c5\na4a8, d5d3, b7c5\na4a8, d5d4, f3e3\na4a8, d5d6, b7d6\na4a8, d5d7, b7c5\na4a8, d5d8, b7c5\na4a8, d5e6, b7c5\na4a8, d5f7, b7c5\na4a8, d5f7, b7d6\na4a8, d5g8, b7c5\na4a8, d5g8, b7d6",
    "r3k3/B5P1/1P1P1P2/3PpK2/8/8/6B1/8 w - - 0 1;f5e6, a8a7, g7g8q\nf5e6, a8a7, g7g8r\nf5e6, a8b8, g7g8q\nf5e6, a8b8, g7g8r\nf5e6, a8c8, g7g8q\nf5e6, a8c8, g7g8r\nf5e6, a8d8, f6f7\nf5e6, a8d8, g7g8q\nf5e6, a8d8, g7g8r\nf5e6, e5e4, g7g8q\nf5e6, e5e4, g7g8r\nf5e6, e8d8, g7g8q\nf5e6, e8d8, g7g8r",
    // TODO check this "r3k3/B5P1/1P1P1P2/3PpK2/8/8/6B1/8 w q e6 0 1;d5e6, a8a7, g7g8q\nd5e6, a8a7, g7g8r\nd5e6, a8b8, g7g8q\nd5e6, a8b8, g7g8r\nd5e6, a8c8, g7g8q\nd5e6, a8c8, g7g8r\nd5e6, a8d8, f6f7\nd5e6, a8d8, g7g8q\nd5e6, a8d8, g7g8r\nd5e6, e8c8, b6b7\nd5e6, e8d8, g7g8q\nd5e6, e8d8, g7g8r",
    "K3Nk2/PP2p3/4Q3/8/8/8/8/8 w - - 0 1;b7b8n, f8e8, e6g8",
    "8/3Q4/k7/8/1P6/1K6/8/8 w - - 4 3;d7c7, a6b5, c7b7",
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
fn test_mate_in_2(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), 3);
    p.analyse();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[1].to_string());
}
