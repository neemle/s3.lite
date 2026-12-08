//! The system volume of the drives follows from the vendor name alone. Under the compatibility profile a drive that holds only
//! the volume of the default name (written by a server that stored the original identifiers there) is served from it; drives
//! that hold both volumes are refused and left as they are; no variable selects another directory.

#[path = "vendor_fixture/mod.rs"]
mod vendor_fixture;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(120);
const DEFAULT_VOLUME: &str = ".s3lite.sys";

/// A directory of drives, removed when the test ends.
struct Drives(PathBuf);

impl Drives {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("s3lite-sys-volume-{tag}-{}", std::process::id()));
        for drive in 1..=4 {
            std::fs::create_dir_all(root.join(format!("d{drive}"))).expect("a drive");
        }
        Self(root)
    }

    fn drive(&self, number: u8) -> PathBuf {
        self.0.join(format!("d{number}"))
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.0.join("server.log")).unwrap_or_default()
    }

    /// Starts the server over the four drives with `environment` on top of a CI/CD run.
    fn start(&self, environment: &[(&str, &str)]) -> Server {
        let address = TcpListener::bind("127.0.0.1:0").expect("a port of this host").local_addr().expect("the address").to_string();
        let output = std::fs::File::create(self.0.join("server.log")).expect("the log");
        let process = Command::new(env!("CARGO_BIN_EXE_s3lite"))
            .env_clear()
            .envs([("S3LITE_CI_CD", "1"), ("HOME", self.0.to_str().expect("a path"))])
            .envs(environment.iter().copied())
            .args(["server", "--address", &address])
            .arg(format!("{}/d{{1...4}}", self.0.display()))
            .stdout(Stdio::from(output.try_clone().expect("the log")))
            .stderr(Stdio::from(output))
            .spawn()
            .expect("the binary starts");
        Server { process, address }
    }
}

impl Drop for Drives {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Server {
    process: Child,
    address: String,
}

impl Server {
    /// Waits until the cluster of `vendor` answers as healthy.
    fn wait_ready(&mut self, vendor: &str, drives: &Drives) {
        let started = Instant::now();
        let healthy = |address: &str| {
            let mut stream = TcpStream::connect(address).ok()?;
            stream.set_read_timeout(Some(Duration::from_secs(20))).ok()?;
            write!(stream, "GET /{vendor}/health/cluster HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\r\n").ok()?;
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).ok()?;
            answer.starts_with(b"HTTP/1.1 200 ").then_some(())
        };
        while healthy(&self.address).is_none() {
            let exited = self.process.try_wait().expect("the process state");
            assert!(exited.is_none() && started.elapsed() < DEADLINE, "not ready ({exited:?}): {}", drives.log());
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// The status the server ends with on its own.
    fn exit_status(&mut self, drives: &Drives) -> ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.process.try_wait().expect("the process state") {
                return status;
            }
            assert!(started.elapsed() < DEADLINE, "still running: {}", drives.log());
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn entries(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory).expect("the drive").map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn the_compat_profile_serves_the_volume_of_the_default_name_when_the_drives_hold_no_other() {
    let name = vendor_fixture::compat_vendor_name();
    let compat = vendor_fixture::compat_vendor().sys_volume();
    let drives = Drives::new("adopt");
    drives.start(&[("VENDOR_COMPAT", &name)]).wait_ready(&name, &drives);
    for number in 1..=4 {
        std::fs::rename(drives.drive(number).join(&compat), drives.drive(number).join(DEFAULT_VOLUME)).expect("the older layout");
    }

    drives.start(&[("VENDOR_COMPAT", &name)]).wait_ready(&name, &drives);

    for number in 1..=4 {
        assert_eq!(entries(&drives.drive(number)), [DEFAULT_VOLUME], "{}", drives.log());
    }
}

#[test]
fn drives_that_hold_both_volumes_are_refused_and_left_as_they_are() {
    let name = vendor_fixture::compat_vendor_name();
    let compat = vendor_fixture::compat_vendor().sys_volume();
    // both on one drive, then each on a drive of its own
    for (tag, holder) in [("both", 1), ("disagree", 2)] {
        let drives = Drives::new(tag);
        std::fs::create_dir(drives.drive(1).join(DEFAULT_VOLUME)).expect("a volume");
        std::fs::create_dir(drives.drive(holder).join(&compat)).expect("a volume");
        let before: Vec<Vec<String>> = (1..=4).map(|number| entries(&drives.drive(number))).collect();

        let status = drives.start(&[("VENDOR_COMPAT", &name)]).exit_status(&drives);

        let log = drives.log();
        assert!(!status.success() && log.contains(DEFAULT_VOLUME) && log.contains(&compat) && log.contains("nothing was changed"), "{tag} {status}: {log}");
        assert!(!log.contains("VENDOR_COMPAT=s3lite"), "the default name does not open an original volume, so it is not the advice: {log}");
        let after: Vec<Vec<String>> = (1..=4).map(|number| entries(&drives.drive(number))).collect();
        assert_eq!(after, before, "{tag}");
    }
}

#[test]
fn no_variable_makes_the_default_profile_open_the_volume_of_an_original_server() {
    let name = vendor_fixture::compat_vendor_name();
    let compat = vendor_fixture::compat_vendor().sys_volume();
    let drives = Drives::new("no-override");
    std::fs::create_dir(drives.drive(1).join(&compat)).expect("a volume");

    let status = drives.start(&[("S3LITE_SYS_DIR", compat.as_str())]).exit_status(&drives);

    let log = drives.log();
    assert!(!status.success() && log.contains(&format!("VENDOR_COMPAT={name}")), "{status}: {log}");
    assert_eq!(entries(&drives.drive(1)), [compat]);
}
