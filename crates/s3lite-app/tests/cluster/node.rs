//! The node processes: how the test starts them, what each runs and how they are stopped.
use crate::probe::signal_this_process;
use crate::server::{ROOT_PASSWORD, ROOT_USER, TempDir, free_port, start_server, wait_for_exit};
use std::hash::{BuildHasher, RandomState};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::time::Duration;

/// The command line of a node, one argument per line.
const ARGUMENTS: &str = "S3LITE_TEST_NODE_ARGUMENTS";

/// The root credentials of the nodes, drawn for each run: the nodes may listen on an address other hosts reach.
static ROOT: LazyLock<[String; 2]> = LazyLock::new(|| [random(ROOT_USER), random(ROOT_PASSWORD)]);

pub fn root_user() -> &'static str {
    &ROOT[0]
}

pub fn root_password() -> &'static str {
    &ROOT[1]
}

/// A word nobody can guess: every `RandomState` has keys from the random source of the system.
fn random(prefix: &str) -> String {
    let word = || RandomState::new().hash_one(prefix);
    format!("{prefix}{:08x}{:08x}", word() >> 32, word() >> 32)
}

pub struct Cluster {
    pub addresses: [String; 2],
    nodes: Vec<Child>,
}

impl Cluster {
    /// Two nodes with two drives each in one erasure set.
    pub fn start(directory: &TempDir) -> Cluster {
        // inside a container a node waits for its peers to resolve to another address than the loopback one
        let host = host_address();
        let addresses = [format!("{host}:{}", free_port()), format!("{host}:{}", free_port())];
        let drives: Vec<String> = (0..4)
            .map(|drive| {
                format!(
                    "http://{}{}",
                    addresses[drive / 2],
                    directory.join(&format!("drive{drive}"))
                )
            })
            .collect();
        let nodes = (0..2)
            .map(|index| spawn(directory, &addresses[index], index, &drives))
            .collect();
        Cluster { addresses, nodes }
    }

    /// Two deployments of one node each, with four drives of their own.
    pub fn sites(directory: &TempDir) -> Cluster {
        let addresses = [
            format!("127.0.0.1:{}", free_port()),
            format!("127.0.0.1:{}", free_port()),
        ];
        let nodes = (0..2)
            .map(|index| {
                let drives: Vec<String> = (0..4)
                    .map(|drive| directory.join(&format!("site{index}-{drive}")))
                    .collect();
                spawn(directory, &addresses[index], index, &drives)
            })
            .collect();
        Cluster { addresses, nodes }
    }

    /// Stops the process of a node where it is: its connections stay open and nothing answers.
    pub fn pause(&self, index: usize) {
        self.signal(index, "STOP");
    }

    pub fn resume(&self, index: usize) {
        self.signal(index, "CONT");
    }

    fn signal(&self, index: usize, signal: &str) {
        let command = format!("kill -{signal} {}", self.nodes[index].id());
        let status = Command::new("sh").args(["-c", &command]).status();
        assert!(status.expect("a shell").success(), "{command}");
    }

    /// Ends the input of the nodes, on which each stops itself, and checks their status.
    pub fn stop(mut self) {
        for node in self.nodes.iter_mut() {
            drop(node.stdin.take());
        }
        for node in self.nodes.iter_mut() {
            let status = node.wait().expect("the node process");
            assert!(status.success(), "a node ended with {status}");
        }
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        for node in self.nodes.iter_mut() {
            let _ = node.kill();
            let _ = node.wait();
        }
    }
}

/// The address this host reaches others from; the loopback address without a route. Nothing is sent.
fn host_address() -> String {
    let routed = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        socket.connect("192.0.2.1:9")?;
        socket.local_addr()
    });
    routed.map_or_else(|_| "127.0.0.1".to_string(), |address| address.ip().to_string())
}

/// The files of a web console, for the nodes to serve.
fn console(directory: &TempDir) -> String {
    let root = directory.join("console");
    std::fs::create_dir_all(&root).expect("the console directory");
    std::fs::write(format!("{root}/index.html"), "<title>console</title>").expect("the index");
    std::fs::write(format!("{root}/app.js"), "start();").expect("the script");
    root
}

fn spawn(directory: &TempDir, address: &str, index: usize, drives: &[String]) -> Child {
    let certs = directory.join(&format!("certs{index}"));
    let mut arguments = vec!["--certs-dir".to_string(), certs, "server".to_string()];
    arguments.extend(["--address".to_string(), address.to_string()]);
    arguments.extend(drives.iter().cloned());
    let mut command = Command::new(std::env::current_exe().expect("this test binary"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("S3LITE_") {
            command.env_remove(name);
        }
    }
    command
        .args(["--exact", "cluster_node", "--nocapture"])
        .env(ARGUMENTS, arguments.join("\n"))
        .env("HOME", directory.join(&format!("home{index}")))
        .env("S3LITE_ROOT_USER", root_user())
        .env("S3LITE_ROOT_PASSWORD", root_password())
        .env(
            "S3LITE_KMS_SECRET_KEY",
            "test-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
        )
        .env("S3LITE_FS_OSYNC", "off")
        .env("S3LITE_CI_CD", "on")
        .env("S3LITE_CONSOLE_DIR", console(directory))
        // a webhook nobody listens on: a notification target that exists and that the server reports as offline
        .env("S3LITE_NOTIFY_WEBHOOK_ENABLE_probe", "on")
        .env(
            "S3LITE_NOTIFY_WEBHOOK_ENDPOINT_probe",
            format!("http://127.0.0.1:{}/", free_port()),
        )
        .stdin(Stdio::piped())
        .spawn()
        .expect("a node process")
}

/// Runs the server of a node until the input of the process ends.
pub fn run_if_asked() {
    let Ok(arguments) = std::env::var(ARGUMENTS) else {
        return;
    };
    let server = start_server(arguments.lines().map(str::to_string).collect());
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).expect("the input of the node");
    signal_this_process("TERM");
    assert_eq!(wait_for_exit(server, Duration::from_secs(120)), 0);
}
