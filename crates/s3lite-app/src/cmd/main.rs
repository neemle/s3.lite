//! PORT OF go-src/cmd/main.go (229 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;

use std::io::{Read, Write};

use once_cell::sync::Lazy;

use s3lite_api::internal::color;
use s3lite_api::internal::logger;
use s3lite_api::pkg::console;
use s3lite_api::pkg::env;
use s3lite_api::pkg::trie;
use s3lite_api::pkg::words;
use s3lite_api::vendor::cli; // cli

// globalFlags - global flags for s3.lite.
pub fn globalFlags(app: App) -> Vec<cli::Flag> {
    let mut flags = globalDirFlags(app);
    flags.extend(globalOutputFlags());
    flags.extend(globalCompatFlags());
    flags
}

/// The configuration and certificate directories (defaults come from the process state).
fn globalDirFlags(app: App) -> Vec<cli::Flag> {
    vec![
        // Deprecated flag, so its hidden now - existing deployments will keep working.
        cli::Flag::String(cli::StringFlag {
            Name: "config-dir, C".to_string(),
            Value: app.rt.default_config_dir.Get(),
            Usage: "[DEPRECATED] path to legacy configuration directory".to_string(),
            Hidden: true,
            ..Default::default()
        }),
        cli::Flag::String(cli::StringFlag {
            Name: "certs-dir, S".to_string(),
            Value: app.rt.default_certs_dir.Get(),
            Usage: "path to certs directory".to_string(),
            ..Default::default()
        }),
    ]
}

/// Startup message and log output switches.
fn globalOutputFlags() -> Vec<cli::Flag> {
    vec![
        cli::Flag::Bool(cli::BoolFlag {
            Name: "quiet".to_string(),
            Usage: "disable startup and info messages".to_string(),
            ..Default::default()
        }),
        cli::Flag::Bool(cli::BoolFlag {
            Name: "anonymous".to_string(),
            Usage: "hide sensitive information from logging".to_string(),
            ..Default::default()
        }),
        cli::Flag::Bool(cli::BoolFlag {
            Name: "json".to_string(),
            Usage: "output logs in JSON format".to_string(),
            ..Default::default()
        }),
    ]
}

/// The (hidden) strict S3 compatibility switches.
fn globalCompatFlags() -> Vec<cli::Flag> {
    vec![
        // Deprecated flag, so its hidden now, existing deployments will keep working.
        cli::Flag::Bool(cli::BoolFlag {
            Name: "compat".to_string(),
            Usage: "enable strict S3 compatibility by turning off certain performance optimizations".to_string(),
            Hidden: true,
            ..Default::default()
        }),
        // This flag is hidden and to be used only during certain performance testing.
        cli::Flag::Bool(cli::BoolFlag {
            Name: "no-compat".to_string(),
            Usage: "disable strict S3 compatibility by turning on certain performance optimizations".to_string(),
            Hidden: true,
            ..Default::default()
        }),
    ]
}

// Help template for s3.lite.
pub const srvHelpTemplate: &str = r#"NAME:
  {{.Name}} - {{.Usage}}

DESCRIPTION:
  {{.Description}}

USAGE:
  {{.HelpName}} {{if .VisibleFlags}}[FLAGS] {{end}}COMMAND{{if .VisibleFlags}}{{end}} [ARGS...]

COMMANDS:
  {{range .VisibleCommands}}{{join .Names ", "}}{{ "\t" }}{{.Usage}}
  {{end}}{{if .VisibleFlags}}
FLAGS:
  {{range .VisibleFlags}}{{.}}
  {{end}}{{end}}
VERSION:
  {{.Version}}
"#;

pub fn newApp(app: App, name: &str) -> cli::App {
    // Collection of s3.lite commands currently supported are.
    let commands: Arc<Mutex<Vec<cli::Command>>> = Arc::new(Mutex::new(Vec::new()));

    // Collection of s3.lite commands currently supported in a trie tree.
    let commandsTree: Arc<Mutex<trie::Trie>> = Arc::new(Mutex::new(trie::NewTrie()));

    // registerCommand registers a cli command.
    let registerCommand = {
        let commands = commands.clone();
        let commandsTree = commandsTree.clone();
        move |command: cli::Command| {
            // avoid registering commands which are not being built (via
            // go:build tags)
            if command.Name == "" {
                return;
            }
            commands.lock().unwrap().push(command.clone());
            commandsTree.lock().unwrap().Insert(&command.Name);
        }
    };

    let findClosestCommands = {
        let commandsTree = commandsTree.clone();
        move |command: &str| -> Vec<String> {
            let commandsTree = commandsTree.lock().unwrap();
            let mut closestCommands: Vec<String> = Vec::new();
            closestCommands.extend(commandsTree.PrefixMatch(command));

            closestCommands.sort();
            // Suggest other close commands - allow missed, wrongly added and
            // even transposed characters
            for value in commandsTree.Walk(commandsTree.Root()) {
                // sort.SearchStrings(closestCommands, value) < len(closestCommands)
                if closestCommands.partition_point(|s| s.as_str() < value.as_str()) < closestCommands.len() {
                    continue;
                }
                // 2 is arbitrary and represents the max
                // allowed number of typed errors
                if words::DamerauLevenshteinDistance(command, &value) < 2 {
                    closestCommands.push(value.clone());
                }
            }

            closestCommands
        }
    };

    // Register all commands.
    registerCommand(serverCmd(app));
    registerCommand(fmtGenCmd(app));
    registerCommand(healthcheckCmd(app));

    // Set up app.
    cli::set_HelpFlag(cli::BoolFlag {
        Name: "help, h".to_string(),
        Usage: "show help".to_string(),
        ..Default::default()
    });
    cli::set_VersionPrinter(Arc::new(printSrvVersion));

    let mut cliApp = cli::NewApp();
    cliApp.Name = name.to_string();
    cliApp.Author = "s3.lite contributors".to_string();
    cliApp.Version = ReleaseTag.to_string();
    cliApp.Usage = "S3-compatible object storage".to_string();
    cliApp.Description = "Run independently maintained, S3-compatible object storage with s3.lite".to_string();
    cliApp.Flags = globalFlags(app);
    cliApp.HideHelpCommand = true; // Hide `help, h`; the top-level `s3.lite --help` already covers it.
    cliApp.Commands = commands.lock().unwrap().clone();
    cliApp.CustomAppHelpTemplate = srvHelpTemplate.to_string();
    cliApp.CommandNotFound = Some(Arc::new(move |ctx: &cli::Context, command: &str| {
        console::Printf(&format!("‘{}’ is not a {} sub-command. See ‘{} --help’.\n", command, ctx.App.Name, ctx.App.Name));
        let closestCommands = findClosestCommands(command);
        if closestCommands.len() > 0 {
            console::Println("");
            console::Println("Did you mean one of these?");
            for cmd in closestCommands.iter() {
                console::Printf(&format!("\t‘{}’\n", cmd));
            }
        }

        std::process::exit(1);
    }));

    cliApp
}

pub fn startupBanner(banner: &mut dyn std::io::Write) {
    let _ = writeln!(banner, "{}", color::Blue("Copyright:") + &color::Bold(&format!(" 2015-{} MinIO, Inc.", upstreamCopyrightEndYear)));
    let _ = writeln!(banner, "{}", color::Blue("Modifications:") + &color::Bold(&format!(" Copyright {}-{} PGSTY", forkCopyrightStartYear, copyrightEndYear())));
    let _ = writeln!(banner, "{}", color::Blue("License:") + &color::Bold(&format!(" {}", SrvLicense)));
    let _ = writeln!(banner, "{}", color::Blue("Version:") + &color::Bold(&format!(" {} ({} {}/{})", ReleaseTag, "rustc", std::env::consts::OS, std::env::consts::ARCH))); // runtime.Version() -> no Rust counterpart
}

pub fn versionBanner(c: &cli::Context) -> std::io::Cursor<Vec<u8>> {
    let mut banner = String::new();
    banner.push_str(&format!("{}\n", color::Bold(&format!("{} version {} (commit-id={})", c.App.Name, c.App.Version, CommitID))));
    banner.push_str(&format!("{}\n", color::Blue("Runtime:") + &color::Bold(&format!(" {} {}/{}", "rustc", std::env::consts::OS, std::env::consts::ARCH)))); // runtime.Version() -> no Rust counterpart
    banner.push_str(&format!("{}\n", color::Blue("License:") + &color::Bold(" GNU AGPLv3 - https://www.gnu.org/licenses/agpl-3.0.html")));
    banner.push_str(&format!("{}\n", color::Blue("Copyright:") + &color::Bold(&format!(" 2015-{} MinIO, Inc.", upstreamCopyrightEndYear))));
    banner.push_str(&format!("{}\n", color::Blue("Modifications:") + &color::Bold(&format!(" Copyright {}-{} PGSTY", forkCopyrightStartYear, copyrightEndYear()))));
    banner.push_str(&format!("{}\n", color::Blue("Source compatibility:") + &color::Bold(" based on s3.lite technology")));
    std::io::Cursor::new(banner.into_bytes())
}

pub fn printSrvVersion(c: &cli::Context) {
    let mut r = versionBanner(c);
    let _ = std::io::copy(&mut r, &mut c.App.Writer());
}

pub static debugNoExit: Lazy<bool> = Lazy::new(|| env::Get("_MINIO_DEBUG_NO_EXIT", "") != "");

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
            if let Err(err) = newApp(app, &appName).Run(&args) {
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
    if let Err(err) = newApp(app, &appName).Run(&args) {
        std::process::exit(1); //nolint:gocritic
    }
}
