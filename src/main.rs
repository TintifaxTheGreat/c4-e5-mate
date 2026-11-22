//! Binary entry point: sets up file logging, then dispatches to the CLI or
//! UCI loop depending on whether arguments were supplied.

mod cmd;

use log::{info, LevelFilter};

fn main() {
    match simple_logging::log_to_file("c4-e5-mate.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
            if std::env::args().len() > 1 {
                cmd::cli::execute();
            } else {
                cmd::uci::Uci::new().execute();
            }
        }
        Err(_) => panic!("Can't open logfile."),
    }
}
