//! `s3lite healthcheck` asks the product's own health path and reads the product's own headers under every vendor name,
//! whether the process environment or the config environment file sets the name. Each probe is its own process: the name is set
//! once per process.

#[path = "vendor_fixture/mod.rs"]
mod vendor_fixture;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Command, Output};

/// Runs `healthcheck --url` with `environment` against a server that answers one request with `headers` and status 503;
/// returns the request line the server saw and what the command did.
fn probe(environment: &[(&str, &str)], headers: &[(String, &str)]) -> (String, Output) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port of this host");
    let url = format!("http://{}", listener.local_addr().expect("the address"));
    let answer: String = headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("the probe connects");
        let mut reader = BufReader::new(stream.try_clone().expect("the stream"));
        let mut request = String::new();
        reader.read_line(&mut request).expect("a request line");
        let mut line = String::new();
        while reader.read_line(&mut line).expect("a header line") > 2 {
            line.clear();
        }
        write!(stream, "HTTP/1.1 503 Service Unavailable\r\n{answer}content-length: 0\r\nconnection: close\r\n\r\n").expect("the answer");
        request
    });
    let output = Command::new(env!("CARGO_BIN_EXE_s3lite"))
        .env_clear()
        .envs(environment.iter().copied())
        .args(["healthcheck", "--url", &url, "cluster"])
        .output()
        .expect("the binary starts");
    (server.join().expect("the server thread"), output)
}

/// The headers a server answers with.
fn health_headers() -> Vec<(String, &'static str)> {
    [("server-status", "offline"), ("write-quorum", "3"), ("read-quorum", "2"), ("healing-drives", "1")]
        .into_iter()
        .map(|(suffix, value)| (format!("x-s3lite-{suffix}"), value))
        .collect()
}

fn assert_probe(request: &str, output: &Output) {
    assert!(request.starts_with("GET /s3lite/health/cluster "), "{request}");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = String::from_utf8_lossy(&output.stderr);
    assert!(report.contains("server-status=offline write-quorum=3 read-quorum=2 healing-drives=1"), "{report}");
}

#[test]
fn the_vendor_name_of_the_process_environment_keeps_the_path_and_the_headers() {
    let name = vendor_fixture::compat_vendor_name();
    let (request, output) = probe(&[("VENDOR_COMPAT", name.as_str())], &health_headers());
    assert_probe(&request, &output);
}

#[test]
fn the_vendor_name_of_the_config_environment_file_keeps_the_path_and_the_headers() {
    let file = std::env::temp_dir().join(format!("s3lite-vendor-healthcheck-{}.env", std::process::id()));
    std::fs::write(&file, format!("VENDOR_COMPAT={}\n", vendor_fixture::compat_vendor_name())).expect("the file");
    let (request, output) = probe(&[("S3LITE_CONFIG_ENV_FILE", file.to_str().expect("a path"))], &health_headers());
    std::fs::remove_file(&file).expect("the file goes");
    assert_probe(&request, &output);
}

#[test]
fn without_a_vendor_name_the_probe_uses_the_default_one() {
    let (request, _) = probe(&[], &[]);
    assert!(request.starts_with("GET /s3lite/health/cluster "), "{request}");
}
