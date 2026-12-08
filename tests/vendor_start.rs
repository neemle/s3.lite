//! A server started under the compatibility profile carries that vendor name everywhere from its first moment: the variables
//! spelled with its prefix reach the code that reads them at start, and no metric keeps the default name.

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

#[test]
fn a_compat_server_reads_its_own_variables_and_names_every_metric_after_the_vendor() {
    let name = vendor_fixture::compat_vendor_name();
    let prefix = name.to_ascii_uppercase();
    let root = std::env::temp_dir().join(format!("s3lite-vendor-start-{}", std::process::id()));
    for drive in 1..=4 {
        std::fs::create_dir_all(root.join(format!("d{drive}"))).expect("a drive");
    }
    let address = TcpListener::bind("127.0.0.1:0").expect("a port of this host").local_addr().expect("the address").to_string();
    let log = root.join("server.log");
    let output = std::fs::File::create(&log).expect("the log");
    // four drives on one disk are only taken in a CI/CD run, which only the vendor's variable asks for here
    let process = Command::new(env!("CARGO_BIN_EXE_s3lite"))
        .env_clear()
        .envs([("VENDOR_COMPAT", name.as_str()), ("HOME", root.to_str().expect("a path"))])
        .env(format!("{prefix}_CI_CD"), "1")
        .env(format!("{prefix}_PROMETHEUS_AUTH_TYPE"), "public")
        .args(["server", "--address", &address])
        .arg(format!("{}/d{{1...4}}", root.display()))
        .stdout(Stdio::from(output.try_clone().expect("the log")))
        .stderr(Stdio::from(output))
        .spawn()
        .expect("the binary starts");
    let mut server = Server { process, root };

    let started = Instant::now();
    while !get(&address, &format!("/{name}/health/cluster")).is_some_and(|(status, _)| status.contains(" 200 ")) {
        let exited = server.process.try_wait().expect("the process state");
        assert!(exited.is_none() && started.elapsed() < READY_DEADLINE, "not ready ({exited:?}): {}", std::fs::read_to_string(&log).unwrap_or_default());
        std::thread::sleep(Duration::from_millis(200));
    }

    for path in [format!("/{name}/v2/metrics/cluster"), format!("/{name}/v2/metrics/node"), format!("/{name}/prometheus/metrics")] {
        let (status, body) = get(&address, &path).expect("the metrics answer");
        assert!(status.contains(" 200 "), "{path}: {status}");
        let metrics = || body.lines().filter(|line| line.starts_with(|first: char| first.is_ascii_alphabetic()));
        assert!(metrics().any(|line| line.starts_with(&format!("{name}_"))), "{path} lists no metric of the vendor:\n{body}");
        let default_named: Vec<&str> = metrics().filter(|line| line.starts_with("s3lite")).collect();
        assert!(default_named.is_empty(), "{path}: {default_named:#?}");
    }
}
