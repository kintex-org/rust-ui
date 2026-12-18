//! Thin binary for `cargo-rui`; all logic lives in the library.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let output = cargo_rui::execute(&args);
    if output.is_error {
        eprint!("{}", output.text);
    } else {
        print!("{}", output.text);
    }
    eprint!("{}", output.stderr);
    ExitCode::from(output.exit_code)
}
