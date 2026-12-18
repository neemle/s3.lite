//! The node processes: how the test starts them, what each runs and how they are stopped.
use crate::probe::signal_this_process;
use crate::server::{ROOT_PASSWORD, ROOT_USER, TempDir, free_port, start_server, wait_for_exit};
use std::hash::{BuildHasher, RandomState};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// The command line of a node, one argument per line.
const ARGUMENTS: &str = "TEST_NODE_ARGUMENTS";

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
        Cluster::listening(|| Cluster::pair(directory, &host))
    }

    fn pair(directory: &TempDir, host: &str) -> Cluster {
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
        let mut cluster = Cluster::without_nodes(addresses);
        for index in 0..2 {
            let node = spawn(directory, &cluster.addresses[index], index, &drives);
            cluster.nodes.push(node);
        }
        cluster
    }

    /// Two deployments of one node each, with four drives of their own.
    pub fn sites(directory: &TempDir) -> Cluster {
        Cluster::listening(|| Cluster::two_sites(directory))
    }

    fn two_sites(directory: &TempDir) -> Cluster {
        let addresses = [
            format!("127.0.0.1:{}", free_port()),
            format!("127.0.0.1:{}", free_port()),
        ];
        let mut cluster = Cluster::without_nodes(addresses);
        for index in 0..2 {
            let drives: Vec<String> = (0..4)
                .map(|drive| directory.join(&format!("site{index}-{drive}")))
                .collect();
            let node = spawn(directory, &cluster.addresses[index], index, &drives);
            cluster.nodes.push(node);
        }
        cluster
    }

    /// The nodes are added one by one, so that those already started are stopped when a later one fails to start.
    fn without_nodes(addresses: [String; 2]) -> Cluster {
        Cluster {
            addresses,
            nodes: Vec::new(),
        }
    }

    /// A port that was free can be taken before the node binds it: a start in which a node ends is made again.
    fn listening(launch: impl Fn() -> Cluster) -> Cluster {
        let started = (0..3).map(|_| launch()).find_map(Cluster::all_alive);
        started.expect("the nodes start")
    }

    /// The cluster once every node listens on its port; none when one of them has ended.
    fn all_alive(mut self) -> Option<Cluster> {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !self.nodes.iter().zip(&self.addresses).all(listens) {
            if self.nodes.iter_mut().any(ended) {
                return None;
            }
            assert!(Instant::now() < deadline, "the nodes do not listen");
            std::thread::sleep(Duration::from_millis(100));
        }
        (!self.nodes.iter_mut().any(ended)).then_some(self)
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

impl Cluster {
    /// The process of the node at the second address.
    pub fn second_process(&self) -> u32 {
        self.nodes[1].id()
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

fn ended(node: &mut Child) -> bool {
    node.try_wait().expect("the status of a node").is_some()
}

/// Whether the process of the node itself listens on the port of the address: that another process answers there says
/// nothing about the node.
fn listens((node, address): (&Child, &String)) -> bool {
    let process = format!("/proc/{}", node.id());
    let port = address.rsplit_once(':').and_then(|(_, port)| port.parse::<u16>().ok());
    let port = format!(":{:04X}", port.expect("the port of a node"));
    let open = std::fs::read_dir(format!("{process}/fd"))
        .into_iter()
        .flatten()
        .flatten();
    let sockets: Vec<String> = open
        .filter_map(|entry| std::fs::read_link(entry.path()).ok())
        .filter_map(|target| socket_of(&target.to_string_lossy()))
        .collect();
    let tables = ["tcp", "tcp6"].map(|table| std::fs::read_to_string(format!("{process}/net/{table}")));
    let mut entries = tables.iter().flatten().flat_map(|table| table.lines());
    entries.any(|entry| {
        let fields: Vec<&str> = entry.split_whitespace().collect();
        // local address, state 0A (listening) and the inode of the socket
        let [_, local, _, "0A", _, _, _, _, _, inode, ..] = fields.as_slice() else {
            return false;
        };
        local.ends_with(&port) && sockets.iter().any(|socket| socket == inode)
    })
}

/// The inode in the target of a link of a socket, `socket:[inode]`.
fn socket_of(target: &str) -> Option<String> {
    let inode = target.strip_prefix("socket:[")?.strip_suffix(']')?;
    Some(inode.to_string())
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

/// A webhook nobody listens on: a notification target that exists and that the server cannot reach.
fn offline_webhook() -> [(&'static str, String); 2] {
    [
        ("S3LITE_NOTIFY_WEBHOOK_ENABLE_probe", "on".to_string()),
        (
            "S3LITE_NOTIFY_WEBHOOK_ENDPOINT_probe",
            format!("http://127.0.0.1:{}/", free_port()),
        ),
    ]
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
        // a runner inside a cluster must not have the health report ask its API server
        .env_remove("KUBERNETES_SERVICE_HOST")
        .env("S3LITE_CONSOLE_DIR", console(directory))
        .envs(offline_webhook())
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
    let input = std::thread::spawn(|| std::io::stdin().read_to_end(&mut Vec::new()));
    while !input.is_finished() {
        assert!(!server.is_finished(), "the server ended on its own");
        std::thread::sleep(Duration::from_millis(100));
    }
    signal_this_process("TERM");
    assert_eq!(wait_for_exit(server, Duration::from_secs(120)), 0);
}
