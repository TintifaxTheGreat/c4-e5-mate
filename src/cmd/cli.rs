//! CLI front end with two mutually exclusive input modes: `--fen FEN`
//! solves one position (default format `best`); `--epd EPD` runs the
//! verification loop over EPD records. Output goes to standard output
//! unless `--out FILE` redirects it.

use crate::cmd::args::{parse_args, usage_and_exit};

pub fn execute() {
    match parse_args() {
        Ok(run) => run(),
        Err(msg) => {
            eprintln!("{}", msg);
            usage_and_exit();
        }
    }
}
