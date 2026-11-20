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
    "2k5/8/4KR2/8/8/8/8/8 w - - 0 1;e6d6, c8b7, d6d7, b7a7, d7c7, a7a8, f6a6\ne6d6, c8b7, d6d7, b7a7, d7c8, a7a8, f6a6\ne6d6, c8b7, d6d7, b7a8, d7c7, a8a7, c7c8, a7a8, f6a6\ne6d6, c8b7, d6d7, b7a8, d7c7, a8a7, f6b6, a7a8, b6a6\ne6d6, c8b7, d6d7, b7a8, d7c7, a8a7, f6c6, a7a8, c6a6\ne6d6, c8b7, d6d7, b7a8, d7c7, a8a7, f6d6, a7a8, d6a6\ne6d6, c8b7, d6d7, b7a8, d7c7, a8a7, f6e6, a7a8, e6a6\ne6d6, c8b7, d6d7, b7a8, d7c7, a8a7, f6g6, a7a8, g6a6\ne6d6, c8b7, d6d7, b7a8, d7c7, a8a7, f6h6, a7a8, h6a6\ne6d6, c8b7, d6d7, b7a8, d7c8, a8a7, c8c7, a7a8, f6a6\ne6d6, c8b7, d6d7, b7a8, d7c8, a8a7, f6c6, a7a8, c6a6\ne6d6, c8b7, d6d7, b7a8, d7c8, a8a7, f6d6, a7a8, d6a6\ne6d6, c8b7, d6d7, b7a8, d7c8, a8a7, f6e6, a7a8, e6a6\ne6d6, c8b7, d6d7, b7a8, d7c8, a8a7, f6g6, a7a8, g6a6\ne6d6, c8b7, d6d7, b7a8, d7c8, a8a7, f6h6, a7a8, h6a6\ne6d6, c8b7, d6d7, b7a8, f6b6, a8a7, d7c7, a7a8, b6a6\ne6d6, c8b7, d6d7, b7b8, d7c6, b8a7, c6c7, a7a8, f6a6\ne6d6, c8b7, d6d7, b7b8, d7c6, b8a7, f6f8, a7a6, f8a8\ne6d6, c8b7, d6d7, b7b8, d7c6, b8a8, c6b6, a8b8, f6f8\ne6d6, c8b7, d6d7, b7b8, d7c6, b8c8, f6f8\ne6d6, c8b8, d6c6, b8a7, c6c7, a7a8, f6a6\ne6d6, c8b8, d6c6, b8a7, f6f8, a7a6, f8a8\ne6d6, c8b8, d6c6, b8a8, c6b6, a8b8, f6f8\ne6d6, c8b8, d6c6, b8c8, f6f8\ne6d6, c8d8, f6f8",
];

#[test_case(0)]

fn test_mate_in_5(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), 9);
    p.analyse();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[1].to_string());
}
