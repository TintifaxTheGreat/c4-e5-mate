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
    "8/4p3/1B6/2N5/2k5/1R4K1/8/7B w - - 0 1;???",
    "B7/1N6/2r5/Q7/2k5/4P3/2K5/8 w - - 0 1;???",
];

#[ignore]
#[test_case(0)]
#[test_case(1)]

fn test_mate_in_4(i: usize) {
    let str: Vec<&str> = TEST_RESOURCE[i].split(";").collect();
    let mut p = Position::new(str[0].to_string(), 7);
    p.analyse_2();
    let r = p.get_solutions();
    assert_eq!(r.to_string(), str[1].to_string());
}
