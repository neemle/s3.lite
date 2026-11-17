//! PORT OF go-src/cmd/main.go (229 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;

use std::io::{Read, Write};

use std::sync::LazyLock;

use s3lite_api::internal::color;
use s3lite_api::internal::logger;
use s3lite_api::pkg::console;
use s3lite_api::pkg::env;
use s3lite_api::pkg::trie;
use s3lite_api::pkg::words;
use super::cli;

/// The names of the commands close to a mistyped one: prefix matches plus the ones one or two typos away.
fn findClosestCommands(command: &str) -> Vec<String> {
    let mut tree = trie::NewTrie();
    for name in cli::COMMAND_NAMES {
        tree.Insert(name);
    }
    let mut closestCommands: Vec<String> = tree.PrefixMatch(command);
    closestCommands.sort();
    // Suggest other close commands - allow missed, wrongly added and even transposed characters
    for value in tree.Walk(tree.Root()) {
        if closestCommands.partition_point(|s| s.as_str() < value.as_str()) < closestCommands.len() {
            continue;
        }
        // 2 is arbitrary and represents the max allowed number of typed errors
        if words::DamerauLevenshteinDistance(command, &value) < 2 {
            closestCommands.push(value.clone());
        }
    }
    closestCommands
}

/// The message of an unknown command, with the commands it may have meant.
fn commandNotFound(appName: &str, command: &str) {
    console::Printf(&format!("\u{2018}{}\u{2019} is not a {} sub-command. See \u{2018}{} --help\u{2019}.\n", command, appName, appName));
    let closestCommands = findClosestCommands(command);
    if !closestCommands.is_empty() {
        console::Println("");
        console::Println("Did you mean one of these?");
        for cmd in closestCommands.iter() {
            console::Printf(&format!("\t\u{2018}{}\u{2019}\n", cmd));
        }
    }
}

/// Parses the command line and runs the command it names.
fn run(app: App, appName: &str, args: &[String]) -> Result<()> {
    let parsed = match cli::parse(appName, args) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => return Ok(()),
        Err(err) => {
            let _ = err.print();
            return Err(err.into());
        }
    };
    if parsed.version {
        printSrvVersion(appName);
        return Ok(());
    }
    match parsed.command {
        Some(command) => runCommand(app, appName, &parsed.global, command),
        None => {
            let _ = cli::command(appName).print_help();
        }
    }
    Ok(())
}

/// Runs one sub-command of the command line.
fn runCommand(app: App, appName: &str, global: &cli::GlobalArgs, command: cli::Commands) {
    match command {
        // serverMain is async in the Rust port; run it to completion from the (sync) command.
        cli::Commands::Server(server) => s3lite_rt::block_on(serverMain(app, &cli::StartArgs::server(global, server))),
        cli::Commands::FmtGen(fmtGen) => fmtGenMain(app, &cli::StartArgs::fmt_gen(global, &fmtGen), &fmtGen.deployment_id),
        cli::Commands::Healthcheck(health) => healthcheckMain(app, global, &health),
        cli::Commands::External(command) => {
            commandNotFound(appName, command.first().map(String::as_str).unwrap_or(""));
            std::process::exit(1);
        }
    }
}

pub fn startupBanner(banner: &mut dyn std::io::Write) {
    let _ = writeln!(banner, "{}", color::Blue("Copyright:") + &color::Bold(&format!(" 2015-{} MinIO, Inc.", upstreamCopyrightEndYear)));
    let _ = writeln!(banner, "{}", color::Blue("Modifications:") + &color::Bold(&format!(" Copyright {}-{} PGSTY", forkCopyrightStartYear, copyrightEndYear())));
    let _ = writeln!(banner, "{}", color::Blue("License:") + &color::Bold(&format!(" {}", SrvLicense)));
    let _ = writeln!(banner, "{}", color::Blue("Version:") + &color::Bold(&format!(" {} ({} {}/{})", ReleaseTag, "rustc", std::env::consts::OS, std::env::consts::ARCH))); // runtime.Version() -> no Rust counterpart
}

pub fn versionBanner(appName: &str) -> std::io::Cursor<Vec<u8>> {
    let mut banner = String::new();
    banner.push_str(&format!("{}\n", color::Bold(&format!("{} version {} (commit-id={})", appName, ReleaseTag, CommitID))));
    banner.push_str(&format!("{}\n", color::Blue("Runtime:") + &color::Bold(&format!(" {} {}/{}", "rustc", std::env::consts::OS, std::env::consts::ARCH)))); // runtime.Version() -> no Rust counterpart
    banner.push_str(&format!("{}\n", color::Blue("License:") + &color::Bold(" GNU AGPLv3 - https://www.gnu.org/licenses/agpl-3.0.html")));
    banner.push_str(&format!("{}\n", color::Blue("Copyright:") + &color::Bold(&format!(" 2015-{} MinIO, Inc.", upstreamCopyrightEndYear))));
    banner.push_str(&format!("{}\n", color::Blue("Modifications:") + &color::Bold(&format!(" Copyright {}-{} PGSTY", forkCopyrightStartYear, copyrightEndYear()))));
    banner.push_str(&format!("{}\n", color::Blue("Source compatibility:") + &color::Bold(" based on s3.lite technology")));
    std::io::Cursor::new(banner.into_bytes())
}

pub fn printSrvVersion(appName: &str) {
    let mut r = versionBanner(appName);
    let _ = std::io::copy(&mut r, &mut std::io::stdout());
}

pub static debugNoExit: LazyLock<bool> = LazyLock::new(|| env::Get("_S3LITE_DEBUG_NO_EXIT", "") != "");

// Main is the s3.lite server entry point.
pub fn Main(app: App, args: Vec<String>) {
    // Set the s3.lite app name.
    let appName = std::path::Path::new(&args[0]).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();

    if *debugNoExit {
        let freeze = |_: i32| {
            // Infinite blocking op
            loop {
                std::thread::park();
            }
        };

        // Override the logger os.Exit()
        *logger::ExitFunc.write() = Arc::new(freeze);

        // defer func() { if err := recover(); ... freeze(-1) }()
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Run the app - exit on error.
            if let Err(err) = run(app, &appName, &args) {
                std::process::exit(1);
            }
        }));
        if let Err(err) = res {
            println!("panic: {:?}", err.downcast_ref::<String>());
            println!("");
            println!("{}", std::backtrace::Backtrace::force_capture()); // string(debug.Stack())
        }
        freeze(-1);
        return;
    }

    // Run the app - exit on error.
    if let Err(err) = run(app, &appName, &args) {
        std::process::exit(1); //nolint:gocritic
    }
}
