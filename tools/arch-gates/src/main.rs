//! The source gates of CI: `arch-gates globals ...` (the census of process-wide statics) and `arch-gates appstate ...` (the
//! AppState ratchet). They judge the repository this tool is built in.

use std::path::Path;
use std::process::ExitCode;

mod appstate;
mod census;
mod files;
mod json;
mod scan;

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("the tool is two folders below the root");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verdict = match args.split_first() {
        Some((gate, rest)) if gate == "globals" => census::cli::run(root, rest),
        Some((gate, rest)) if gate == "appstate" => appstate::run(root, rest),
        _ => Err("usage: arch-gates globals|appstate [arguments]".to_string()),
    };
    match verdict {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("arch-gates: {message}");
            ExitCode::FAILURE
        }
    }
}
