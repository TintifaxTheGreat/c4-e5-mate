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
    "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1;d6f7",
    "8/8/8/8/1b6/1k6/8/KB6 b - - 0 1;b4c3",
];

#[test_case(0)]
#[test_case(1)]

fn test_mate_in_1(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), 1);
    p.analyse_2();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[1].to_string());
}
