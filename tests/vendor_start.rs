//! A server started under the compatibility profile keeps the product's own names on the wire: health and metrics paths and
//! metric names; the variables spelled with the vendor's prefix are not read.

#[path = "vendor_fixture/mod.rs"]
mod vendor_fixture;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const READY_DEADLINE: Duration = Duration::from_secs(120);

/// The server process, killed with its drives removed when the test ends.
struct Server {
    process: Child,
    root: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The status line and the body of `GET path`, `None` while the server does not answer.
fn get(address: &str, path: &str) -> Option<(String, String)> {
    let mut stream = TcpStream::connect(address).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(20))).ok()?;
    write!(stream, "GET {path} HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\r\n").ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let (status, body) = answer.split_once("\r\n")?;
    Some((status.to_string(), body.to_string()))
}

/// A server over four drives under the vendor name `name`, with `environment` on top of a CI/CD run, once its cluster is healthy.
fn start(tag: &str, name: &str, environment: &[(&str, &str)]) -> (Server, String) {
    let root = std::env::temp_dir().join(format!("s3lite-vendor-start-{tag}-{}", std::process::id()));
    for drive in 1..=4 {
        std::fs::create_dir_all(root.join(format!("d{drive}"))).expect("a drive");
    }
    let address = TcpListener::bind("127.0.0.1:0").expect("a port of this host").local_addr().expect("the address").to_string();
    let log = root.join("server.log");
    let output = std::fs::File::create(&log).expect("the log");
    // four drives on one disk are only taken in a CI/CD run
    let process = Command::new(env!("CARGO_BIN_EXE_s3lite"))
        .env_clear()
        .envs([("VENDOR_COMPAT", name), ("HOME", root.to_str().expect("a path")), ("S3LITE_CI_CD", "1")])
        .envs(environment.iter().copied())
        .args(["server", "--address", &address])
        .arg(format!("{}/d{{1...4}}", root.display()))
        .stdout(Stdio::from(output.try_clone().expect("the log")))
        .stderr(Stdio::from(output))
        .spawn()
        .expect("the binary starts");
    let mut server = Server { process, root };

    let started = Instant::now();
    while !get(&address, "/s3lite/health/cluster").is_some_and(|(status, _)| status.contains(" 200 ")) {
        let exited = server.process.try_wait().expect("the process state");
        assert!(exited.is_none() && started.elapsed() < READY_DEADLINE, "not ready ({exited:?}): {}", std::fs::read_to_string(&log).unwrap_or_default());
        std::thread::sleep(Duration::from_millis(200));
    }
    (server, address)
}

const METRICS_PATHS: [&str; 3] = ["/s3lite/v2/metrics/cluster", "/s3lite/v2/metrics/node", "/s3lite/prometheus/metrics"];

#[test]
fn a_compat_server_serves_the_products_paths_and_metric_names() {
    let name = vendor_fixture::compat_vendor_name();
    let (_server, address) = start("wire", &name, &[("S3LITE_PROMETHEUS_AUTH_TYPE", "public")]);

    for path in METRICS_PATHS {
        let (status, body) = get(&address, path).expect("the metrics answer");
        assert!(status.contains(" 200 "), "{path}: {status}");
        let metrics = || body.lines().filter(|line| line.starts_with(|first: char| first.is_ascii_alphabetic()));
        assert!(metrics().any(|line| line.starts_with("s3lite_")), "{path} lists no metric of the product:\n{body}");
        let vendor_named: Vec<&str> = metrics().filter(|line| line.starts_with(&name)).collect();
        assert!(vendor_named.is_empty(), "{path}: {vendor_named:#?}");
    }
    let (status, _) = get(&address, &format!("/{name}/health/cluster")).expect("an answer");
    assert!(!status.contains(" 200 "), "the vendor's health path is not served: {status}");
}

#[test]
fn a_compat_server_does_not_read_the_variables_of_the_vendor() {
    let name = vendor_fixture::compat_vendor_name();
    let ignored = format!("{}_PROMETHEUS_AUTH_TYPE", name.to_ascii_uppercase());
    let (_server, address) = start("env", &name, &[(&ignored, "public")]);

    let (status, _) = get(&address, METRICS_PATHS[0]).expect("an answer");
    assert!(status.contains(" 403 "), "the metrics still ask for a token: {status}");
}
