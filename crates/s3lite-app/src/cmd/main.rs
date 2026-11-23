//! PORT OF go-src/cmd/main.go (229 lines)
#![warn(unused_must_use)]
use crate::cmd::{App, healthcheck_main, server_main};
use crate::cmd::process_handles::{RestartFn, RootHandles};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{FORK_COPYRIGHT_START_YEAR, cfg, cmd, copyright_end_year};
#[cfg(test)]
use s3lite_kernel::domain::kernel::hostaddr::tests;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_services::cmd::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::io::Write as _;



use s3lite_api::internal::color;
use s3lite_api::pkg::console;
use s3lite_api::pkg::trie;
use s3lite_api::pkg::words;
use super::cli;

/// The names of the commands close to a mistyped one: prefix matches plus the ones one or two typos away.
fn find_closest_commands(command: &str) -> Vec<String> {
    let mut tree = trie::new_trie();
    for name in cli::COMMAND_NAMES {
        tree.insert(name);
    }
    let mut closest_commands: Vec<String> = tree.prefix_match(command);
    closest_commands.sort();
    // Suggest other close commands - allow missed, wrongly added and even transposed characters
    for value in tree.walk(tree.root()) {
        if closest_commands.partition_point(|candidate| candidate.as_str() < value.as_str()) < closest_commands.len() {
            continue;
        }
        // 2 is arbitrary and represents the max allowed number of typed errors
        if words::damerau_levenshtein_distance(command, &value) < 2 {
            closest_commands.push(value);
        }
    }
    closest_commands
}

/// The message of an unknown command, with the commands it may have meant.
fn command_not_found(app_name: &str, command: &str) {
    console::printf(&format!("\u{2018}{command}\u{2019} is not a {app_name} sub-command. See \u{2018}{app_name} --help\u{2019}.\n"));
    let closest_commands = find_closest_commands(command);
    if !closest_commands.is_empty() {
        console::println("");
        console::println("Did you mean one of these?");
        for cmd in closest_commands.iter() {
            console::printf(&format!("\t\u{2018}{cmd}\u{2019}\n"));
        }
    }
}

/// Parses the command line and runs the command it names; returns the exit status of the process.
fn run(app: App, restart: RestartFn, app_name: &str, args: &[String]) -> i32 {
    let parsed = match cli::parse(app_name, args) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => return 0,
        Err(error) => {
            let _ = error.print();
            return 1;
        }
    };
    if parsed.version {
        print_srv_version(app_name);
        return 0;
    }
    match parsed.command {
        Some(command) => run_command(app, restart, app_name, &parsed.global, command),
        None => {
            let _ = cli::command(app_name).print_help();
            0
        }
    }
}

/// Runs one sub-command of the command line; returns the exit status of the process.
fn run_command(app: App, restart: RestartFn, app_name: &str, global: &cli::GlobalArgs, command: cli::Commands) -> i32 {
    match command {
        // serverMain is async in the Rust port; run it to completion from the (sync) command.
        cli::Commands::Server(server) => s3lite_rt::block_on(server_main(app, &RootHandles::new(restart), &cli::StartArgs::server(global, server))),
        cli::Commands::Healthcheck(health) => healthcheck_main(app, global, &health),
        cli::Commands::External(command) => {
            command_not_found(app_name, command.first().map(String::as_str).unwrap_or(""));
            1
        }
    }
}

/// The text of `--version`.
pub(crate) fn version_banner(app_name: &str) -> String {
    let mut banner = String::new();
    banner.push_str(&format!("{}\n", color::bold(&format!("{app_name} version {RELEASE_TAG} (commit-id={COMMIT_ID})"))));
    banner.push_str(&format!("{}\n", color::blue("Runtime:") + &color::bold(&format!(" {} {}/{}", "rustc", std::env::consts::OS, std::env::consts::ARCH)))); // runtime.Version() -> no Rust counterpart
    banner.push_str(&format!("{}\n", color::blue("License:") + &color::bold(" GNU AGPLv3 - https://www.gnu.org/licenses/agpl-3.0.html")));
    banner.push_str(&format!("{}\n", color::blue("Copyright:") + &color::bold(&format!(" 2015-{UPSTREAM_COPYRIGHT_END_YEAR} MinIO, Inc."))));
    banner.push_str(&format!("{}\n", color::blue("Modifications:") + &color::bold(&format!(" Copyright {}-{} PGSTY", FORK_COPYRIGHT_START_YEAR, copyright_end_year()))));
    banner.push_str(&format!("{}\n", color::blue("Source compatibility:") + &color::bold(" based on s3.lite technology")));
    banner
}

pub(crate) fn print_srv_version(app_name: &str) {
    print!("{}", version_banner(app_name));
}

/// The s3.lite server entry point: runs the command line `args` (the program name first) and returns the exit status.
pub(crate) fn main(app: App, restart: RestartFn, args: &[String]) -> i32 {
    // Set the s3.lite app name.
    let app_name = args.first().and_then(|program| std::path::Path::new(program).file_name()).map_or_else(String::new, |name| name.to_string_lossy().to_string());
    run(app, restart, &app_name, args)
}

#[cfg(test)]
mod tests;
