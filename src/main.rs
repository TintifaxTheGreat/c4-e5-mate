use log::{info, LevelFilter};
//mod cmd;


/// Main function to be used with a UCI chess gui
fn main() {
    match simple_logging::log_to_file("c4e5r.log", LevelFilter::Info) {
        Ok(_) => {
            info!("Startup completed.");
        }

        Err(_) => panic!("Can't open logfile."),
    }
}
