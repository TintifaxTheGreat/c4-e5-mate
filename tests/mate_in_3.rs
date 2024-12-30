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
    "3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - - 1 0;c3e5, d6c5, e1c1, a2c4, b2b4\nc3e5, d6c5, e1c1, e6c4, b2b4",
    "8/8/1B6/2N1p3/2k3K1/1R6/8/7B w - - 0 1;g4f5, c4d4, c5b7, d4c4, b7a5\ng4f5, e5e4, f5e5, e4e3, h1d5",
];

#[test_case(0)]
#[test_case(1)]

fn test_mate_in_3(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), 5);
    p.analyse_2();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[1].to_string());
}
