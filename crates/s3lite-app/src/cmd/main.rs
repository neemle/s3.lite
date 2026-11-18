//! PORT OF go-src/cmd/main.go (229 lines)
#![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;


use std::sync::LazyLock;

use s3lite_api::internal::color;
use s3lite_api::internal::logger;
use s3lite_api::pkg::console;
use s3lite_api::pkg::env;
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

/// Parses the command line and runs the command it names.
fn run(app: App, app_name: &str, args: &[String]) -> Result<()> {
    let parsed = match cli::parse(app_name, args) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => return Ok(()),
        Err(error) => {
            let _ = error.print();
            return Err(error.into());
        }
    };
    if parsed.version {
        print_srv_version(app_name);
        return Ok(());
    }
    match parsed.command {
        Some(command) => run_command(app, app_name, &parsed.global, command),
        None => {
            let _ = cli::command(app_name).print_help();
        }
    }
    Ok(())
}

/// Runs one sub-command of the command line.
fn run_command(app: App, app_name: &str, global: &cli::GlobalArgs, command: cli::Commands) {
    match command {
        // serverMain is async in the Rust port; run it to completion from the (sync) command.
        cli::Commands::Server(server) => s3lite_rt::block_on(server_main(app, &cli::StartArgs::server(global, server))),
        cli::Commands::FmtGen(fmt_gen) => fmt_gen_main(app, &cli::StartArgs::fmt_gen(global, &fmt_gen), &fmt_gen.deployment_id),
        cli::Commands::Healthcheck(health) => healthcheck_main(app, global, &health),
        cli::Commands::External(command) => {
            command_not_found(app_name, command.first().map(String::as_str).unwrap_or(""));
            std::process::exit(1);
        }
    }
}

pub(crate) fn startup_banner(banner: &mut dyn std::io::Write) {
    let _ = writeln!(banner, "{}", color::blue("Copyright:") + &color::bold(&format!(" 2015-{UPSTREAM_COPYRIGHT_END_YEAR} MinIO, Inc.")));
    let _ = writeln!(banner, "{}", color::blue("Modifications:") + &color::bold(&format!(" Copyright {}-{} PGSTY", FORK_COPYRIGHT_START_YEAR, copyright_end_year())));
    let _ = writeln!(banner, "{}", color::blue("License:") + &color::bold(&format!(" {SRV_LICENSE}")));
    let _ = writeln!(banner, "{}", color::blue("Version:") + &color::bold(&format!(" {} ({} {}/{})", RELEASE_TAG, "rustc", std::env::consts::OS, std::env::consts::ARCH))); // runtime.Version() -> no Rust counterpart
}

pub(crate) fn version_banner(app_name: &str) -> std::io::Cursor<Vec<u8>> {
    let mut banner = String::new();
    banner.push_str(&format!("{}\n", color::bold(&format!("{app_name} version {RELEASE_TAG} (commit-id={COMMIT_ID})"))));
    banner.push_str(&format!("{}\n", color::blue("Runtime:") + &color::bold(&format!(" {} {}/{}", "rustc", std::env::consts::OS, std::env::consts::ARCH)))); // runtime.Version() -> no Rust counterpart
    banner.push_str(&format!("{}\n", color::blue("License:") + &color::bold(" GNU AGPLv3 - https://www.gnu.org/licenses/agpl-3.0.html")));
    banner.push_str(&format!("{}\n", color::blue("Copyright:") + &color::bold(&format!(" 2015-{UPSTREAM_COPYRIGHT_END_YEAR} MinIO, Inc."))));
    banner.push_str(&format!("{}\n", color::blue("Modifications:") + &color::bold(&format!(" Copyright {}-{} PGSTY", FORK_COPYRIGHT_START_YEAR, copyright_end_year()))));
    banner.push_str(&format!("{}\n", color::blue("Source compatibility:") + &color::bold(" based on s3.lite technology")));
    std::io::Cursor::new(banner.into_bytes())
}

pub(crate) fn print_srv_version(app_name: &str) {
    let mut banner = version_banner(app_name);
    let _ = std::io::copy(&mut banner, &mut std::io::stdout());
}

pub(crate) static DEBUG_NO_EXIT: LazyLock<bool> = LazyLock::new(|| env::get_value("_S3LITE_DEBUG_NO_EXIT", "") != "");

// Main is the s3.lite server entry point.
pub(crate) fn main(app: App, args: Vec<String>) {
    // Set the s3.lite app name.
    let app_name = std::path::Path::new(&args[0]).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();

    if *DEBUG_NO_EXIT {
        let freeze = |_: i32| {
            // Infinite blocking op
            loop {
                std::thread::park();
            }
        };

        // Override the logger os.Exit()
        *logger::EXIT_FUNC.write() = Arc::new(freeze);

        // defer func() { if err := recover(); ... freeze(-1) }()
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Run the app - exit on error.
            if let Err(_err) = run(app, &app_name, &args) {
                std::process::exit(1);
            }
        }));
        if let Err(error) = res {
            println!("panic: {:?}", error.downcast_ref::<String>());
            println!("");
            println!("{}", std::backtrace::Backtrace::force_capture()); // string(debug.Stack())
        }
        freeze(-1);
        return;
    }

    // Run the app - exit on error.
    if let Err(_err) = run(app, &app_name, &args) {
        std::process::exit(1); //nolint:gocritic
    }
}
