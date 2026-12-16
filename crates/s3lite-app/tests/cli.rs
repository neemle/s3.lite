//! The command line of the process, each run a process of this test binary: help, version, mistyped commands and the
//! health probe against a running server, against a closed port and with bad arguments.
#[path = "common/probe.rs"]
mod probe;
#[path = "common/server.rs"]
mod server;

use probe::{http_client, signal_this_process, status_of, wait_until};
use server::{ROOT_PASSWORD, ROOT_USER, TempDir, free_port, start_server, wait_for_exit};
use std::io::Read;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// The command line of a process, one argument per line.
const ARGUMENTS: &str = "S3LITE_TEST_CLI_ARGUMENTS";

/// The process of one command line: a server runs until the input of the process ends, any other command ends it with its
/// status.
#[test]
fn program() {
    let Ok(arguments) = std::env::var(ARGUMENTS) else {
        return;
    };
    let arguments: Vec<String> = arguments.lines().map(str::to_string).collect();
    let serves =
        arguments.iter().any(|argument| argument == "server") && !arguments.iter().any(|argument| argument == "--help");
    let command = start_server(arguments);
    if serves {
        let mut input = Vec::new();
        std::io::stdin()
            .read_to_end(&mut input)
            .expect("the input of the server");
        signal_this_process("TERM");
    }
    std::process::exit(wait_for_exit(command, Duration::from_secs(120)));
}

fn command(directory: &TempDir, arguments: &[&str]) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("this test binary"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("S3LITE_") {
            command.env_remove(name);
        }
    }
    command
        .args(["--exact", "program", "--nocapture"])
        .env(ARGUMENTS, arguments.join("\n"))
        .env("HOME", directory.join("home"))
        .env("S3LITE_ROOT_USER", ROOT_USER)
        .env("S3LITE_ROOT_PASSWORD", ROOT_PASSWORD)
        .env("S3LITE_FS_OSYNC", "off")
        .env("S3LITE_CI_CD", "on");
    command
}

fn run(directory: &TempDir, arguments: &[&str]) -> Output {
    let mut child = command(directory, arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("a process");
    let deadline = Instant::now() + Duration::from_secs(120);
    while child.try_wait().expect("the status of the process").is_none() {
        assert_before(deadline, &mut child, arguments);
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().expect("the output of the process")
}

/// Ends a command that runs past its deadline and fails the test.
fn assert_before(deadline: Instant, child: &mut Child, arguments: &[&str]) {
    if Instant::now() > deadline {
        let _ = child.kill();
        let _ = child.wait();
        panic!("{arguments:?} did not end");
    }
}

fn text(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    format!("{stdout}{}", String::from_utf8_lossy(&output.stderr))
}

/// The status of the command is `status` and its output has the words.
fn expect(directory: &TempDir, arguments: &[&str], status: i32, words: &str) {
    let output = run(directory, arguments);
    let text = text(&output);
    assert_eq!(output.status.code(), Some(status), "{arguments:?}: {text}");
    assert!(text.contains(words), "{arguments:?}: {text}");
}

#[test]
fn help_version_and_mistyped_commands() {
    let directory = TempDir::new("cli-help");
    expect(&directory, &[], 0, "server");
    expect(&directory, &["--help"], 0, "healthcheck");
    expect(&directory, &["server", "--help"], 0, "--address");
    expect(&directory, &["--version"], 0, "version");
    expect(&directory, &["servr"], 1, "Did you mean one of these?");
    expect(&directory, &["zzzzzzzz"], 1, "sub-command");
    expect(&directory, &["--no-such-flag"], 1, "");
}

#[test]
fn a_probe_that_cannot_reach_a_server_fails() {
    let directory = TempDir::new("cli-unreachable");
    let port = free_port();
    let url = format!("http://127.0.0.1:{port}");
    let address = format!(":{port}");
    expect(
        &directory,
        &["healthcheck", "--url", &url, "--timeout", "2s"],
        1,
        "unreachable",
    );
    expect(
        &directory,
        &["healthcheck", "--address", &address, "cluster"],
        1,
        "unreachable",
    );
    expect(
        &directory,
        &["--json", "healthcheck", "--url", &url],
        1,
        "\"healthy\":false",
    );
}

#[test]
fn probe_arguments_that_make_no_sense_are_refused() {
    let directory = TempDir::new("cli-arguments");
    for bad in [
        ["--url", "ftp://host"],
        ["--url", "no url"],
        ["--address", "nothing"],
        ["--address", "a:b:c"],
    ] {
        expect(&directory, &["healthcheck", bad[0], bad[1]], 1, "");
    }
    expect(&directory, &["healthcheck", "no-such-check"], 1, "unknown check");
    expect(&directory, &["healthcheck", "live", "ready"], 1, "too many arguments");
    expect(
        &directory,
        &["healthcheck", "--maintenance", "ready"],
        1,
        "cluster check only",
    );
    expect(&directory, &["healthcheck", "--timeout", "soon"], 1, "soon");
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn every_probe_of_a_running_server_succeeds() {
    let directory = TempDir::new("cli-probe");
    let address = format!("127.0.0.1:{}", free_port());
    let certs = directory.join("certs");
    let drives: Vec<String> = (0..4).map(|drive| directory.join(&format!("drive{drive}"))).collect();
    let mut arguments = vec!["--certs-dir", &certs, "server", "--address", &address];
    arguments.extend(drives.iter().map(String::as_str));
    let mut server = Server(
        command(&directory, &arguments)
            .stdin(Stdio::piped())
            .spawn()
            .expect("a server process"),
    );
    ready(&address);
    probes(&directory, &address);
    drop(server.0.stdin.take());
    let status = server.0.wait().expect("the server process");
    assert!(status.success(), "the server ended with {status}");
}

/// Waits for the cluster probe: the readiness probe answers 200 also before the object layer is initialized.
fn ready(address: &str) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let http = http_client();
    let url = format!("http://{address}/s3lite/health/cluster");
    let answers = || async { status_of(&http, &url).await == Some(200) };
    runtime.block_on(wait_until("the server is healthy", Duration::from_secs(180), answers));
}

fn probes(directory: &TempDir, address: &str) {
    for check in ["live", "ready", "cluster", "cluster-read"] {
        expect(directory, &["healthcheck", "--address", address, check], 0, ": ok");
    }
    expect(
        directory,
        &["--json", "healthcheck", "--address", address, "cluster"],
        0,
        "\"healthy\":true",
    );
    let url = format!("http://{address}/ignored/path");
    expect(directory, &["healthcheck", "--url", &url], 0, "live: ok");
    let quiet = run(directory, &["--quiet", "healthcheck", "--address", address]);
    assert_eq!(quiet.status.code(), Some(0), "{}", text(&quiet));
    // taking the only node away would leave no write quorum
    let maintenance = run(
        directory,
        &["healthcheck", "--address", address, "--maintenance", "cluster"],
    );
    assert_eq!(maintenance.status.code(), Some(1), "{}", text(&maintenance));
}
