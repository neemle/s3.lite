//! PORT OF go-src/main.go -- the composition root: install the adapters, build the runtime, run the server.
//!
//! The root package (`s3lite`) is a trivial binary that calls [`main`] and ends the process with the status it returns;
//! everything that wires the process together lives here, at the top rank (R9): the process entry (`cmd`: CLI,
//! `serverMain`, `commonMain`, signals), the installers of the library crates' environments (`bootstrap`) and nothing else.
#![warn(unused_must_use)]
mod bootstrap;
mod cmd;
#[cfg(test)]
mod testkit;

pub use cmd::RestartFn;
pub use s3lite_services::cmd::restart_process;

/// The process entry: install the adapters and envs, build the tokio runtime, run `cmd::Main` on a blocking thread. `arguments`
/// is the command line (the program name first), `restart` starts the process again when the admin API asks for a restart.
/// Returns the exit status of the process.
pub fn main(arguments: Vec<String>, restart: RestartFn) -> std::io::Result<i32> {
    // Go: package inits (incl. `_ "internal/init"`) run before main; here they install the adapters and envs of the crates.
    // The one process state: built here, leaked for the life of the process and handed down (there is no accessor).
    let app: &'static s3lite_api::cmd::AppState = Box::leak(Box::new(s3lite_api::cmd::AppState::new()));
    bootstrap::init_all(app);
    build_runtime().and_then(|runtime| {
        // cmd::Main (flags -> server context -> serverMain) is a sync fn that may block_on internally; run it on a blocking
        // thread of the runtime so that Handle::current() is available to it.
        let status = {
            let _guard = runtime.enter();
            runtime.block_on(async move { tokio::task::spawn_blocking(move || cmd::main(app, restart, &arguments)).await.map_err(std::io::Error::other) })
        };
        // a task of the server that does not end must not keep the process from ending
        runtime.shutdown_timeout(RUNTIME_SHUTDOWN_GRACE);
        status
    })
}

/// How long the tasks of the runtime get to end once the command is done.
const RUNTIME_SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

fn build_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    let workers = std::cmp::max(4, std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(4));
    tokio::runtime::Builder::new_multi_thread().worker_threads(workers).enable_all().build()
}
