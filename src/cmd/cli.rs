//! CLI front end with two mutually exclusive input modes.
//!
//! `--fen FEN` solves one position and writes the solution in the chosen
//! format, defaulting to `best`: the mate distance followed by every root move
//! that achieves it. `--epd EPD` runs the mate-track verification loop over EPD
//! records and prints a summary. A bare argument is a value; a value
//! prefixed with `@` is read from a file.
//!
//! Every format writes to standard output unless `--out FILE` redirects it, so
//! progress and summary reporting moves to standard error whenever standard
//! output is carrying the solution.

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
