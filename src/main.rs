//! The `s3lite` binary: the whole composition root lives in the `s3lite-app` crate.
#![warn(unused_must_use)]

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    match s3lite_app::main(arguments, s3lite_app::restart_process) {
        Ok(status) => std::process::exit(status),
        Err(error) => {
            eprintln!("s3lite: {error}");
            std::process::exit(1)
        }
    }
}
