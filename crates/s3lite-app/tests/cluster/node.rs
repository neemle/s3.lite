//! The node processes: how the test starts them, what each runs and how they are stopped.
use crate::probe::signal_this_process;
use crate::server::{ROOT_PASSWORD, ROOT_USER, TempDir, free_port, start_server, wait_for_exit};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The command line of a node, one argument per line.
const ARGUMENTS: &str = "S3LITE_TEST_NODE_ARGUMENTS";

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

fn spawn(directory: &TempDir, address: &str, index: usize, drives: &[String]) -> Child {
    let certs = directory.join(&format!("certs{index}"));
    let mut arguments = vec!["--certs-dir".to_string(), certs, "server".to_string()];
    arguments.extend(["--address".to_string(), address.to_string()]);
    arguments.extend(drives.iter().cloned());
    Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", "cluster_node", "--nocapture"])
        .env(ARGUMENTS, arguments.join("\n"))
        .env("HOME", directory.join(&format!("home{index}")))
        .env("S3LITE_ROOT_USER", ROOT_USER)
        .env("S3LITE_ROOT_PASSWORD", ROOT_PASSWORD)
        .env("S3LITE_PROMETHEUS_AUTH_TYPE", "public")
        .env(
            "S3LITE_KMS_SECRET_KEY",
            "test-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
        )
        .env("S3LITE_FS_OSYNC", "off")
        .env("S3LITE_CI_CD", "on")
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
