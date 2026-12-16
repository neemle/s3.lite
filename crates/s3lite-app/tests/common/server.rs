//! Helpers of the tests that run the whole server in the test process: a free port, a temporary directory, the server on its
//! own thread, and a signal to this process. Each test binary starts one server (a stopped server cancels the context of the
//! process for good).
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const ROOT_USER: &str = "integrationuser";
pub const ROOT_PASSWORD: &str = "integrationpassword";

/// A directory that is removed when the value drops.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let path = std::env::temp_dir().join(format!("s3lite-app-it-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    pub fn join(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A port that is free right now.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The process is not restarted by a test: asking for it is an error.
pub fn no_restart() -> anyhow::Result<()> {
    Err(anyhow::anyhow!("a test does not restart its process"))
}

/// The command line `s3lite <arguments>`.
pub fn command_line(arguments: &[String]) -> Vec<String> {
    std::iter::once("s3lite".to_string())
        .chain(arguments.iter().cloned())
        .collect()
}

/// Runs the process entry on its own thread; the thread ends with the exit status of the server.
pub fn start_server(arguments: Vec<String>) -> std::thread::JoinHandle<std::io::Result<i32>> {
    std::thread::spawn(move || s3lite_app::main(command_line(&arguments), no_restart))
}

/// Waits until the server ends and returns its exit status.
pub fn wait_for_exit(server: std::thread::JoinHandle<std::io::Result<i32>>, limit: Duration) -> i32 {
    let deadline = Instant::now() + limit;
    while !server.is_finished() {
        assert!(Instant::now() < deadline, "the server did not stop within {limit:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    server
        .join()
        .expect("the server thread did not panic")
        .expect("the runtime of the server started")
}
