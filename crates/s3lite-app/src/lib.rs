//! PORT OF go-src/main.go -- the composition root: install the adapters, build the runtime, run the server.
//!
//! The root package (`s3lite`) is a trivial binary that calls [`main`]; everything that wires the process together
//! lives here, at the top rank (R9): the process entry (`cmd`: CLI, `serverMain`, `commonMain`, signals), the
//! installers of the library crates' environments (`bootstrap`) and nothing else.
#![warn(unused_must_use)]
mod bootstrap;
mod cmd;

/// The process entry: install the adapters and envs, build the tokio runtime, run `cmd::Main` on a blocking thread.
pub fn main() {
    // Go: package inits (incl. `_ "internal/init"`) run before main; here they install the adapters and envs of the crates.
    // The one process state: built here, leaked for the life of the process and handed down (there is no accessor).
    let app: &'static s3lite_api::cmd::AppState = Box::leak(Box::new(s3lite_api::cmd::AppState::new()));
    bootstrap::init_all(app);
    let runtime = build_runtime();
    let args: Vec<String> = std::env::args().collect();
    // cmd::Main (flags -> server context -> serverMain) is a sync fn that may block_on internally; run it on a blocking
    // thread of the runtime so that Handle::current() is available to it.
    let _guard = runtime.enter();
    runtime.block_on(async move {
        let status = tokio::task::spawn_blocking(move || cmd::main(app, &args)).await.expect("s3lite::cmd::Main panicked");
        if status != 0 {
            std::process::exit(status);
        }
    });
}

fn build_runtime() -> tokio::runtime::Runtime {
    let workers = std::cmp::max(4, std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(4));
    tokio::runtime::Builder::new_multi_thread().worker_threads(workers).enable_all().build().expect("tokio runtime")
}
