//! Binary entry point: dispatches to the CLI or UCI loop depending on
//! whether arguments were supplied.

mod cmd;

fn main() {
    if std::env::args().len() > 1 {
        cmd::cli::execute();
    } else {
        cmd::uci::Uci::new().execute();
    }
}
