use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn result(check: &str) -> HealthcheckResult {
    HealthcheckResult { check: check.to_string(), ..Default::default() }
}

fn healthcheck_args(checks: &[&str], maintenance: bool) -> HealthcheckArgs {
    HealthcheckArgs {
        address: ":9000".to_string(),
        url: String::new(),
        maintenance,
        timeout: None,
        check: checks.iter().map(|check| (*check).to_string()).collect(),
    }
}

#[test]
fn the_line_names_the_check_and_what_went_wrong() {
    let unreachable = HealthcheckResult { err: "connection refused".to_string(), ..result("live") };
    assert_eq!(unreachable.line(), "live: unreachable (connection refused)");

    let healthy = HealthcheckResult { healthy: true, status_code: 200, duration_ms: 7, ..result("ready") };
    assert_eq!(healthy.line(), "ready: ok (200, 7ms)");

    let unhealthy = HealthcheckResult {
        status_code: 503,
        server_status: "starting".to_string(),
        write_quorum: "3".to_string(),
        read_quorum: "2".to_string(),
        healing_drives: "1".to_string(),
        ..result("cluster")
    };
    assert_eq!(unhealthy.line(), "cluster: unhealthy (503) server-status=starting write-quorum=3 read-quorum=2 healing-drives=1");

    let maintenance = HealthcheckResult { status_code: 412, ..result("cluster") };
    assert_eq!(maintenance.line(), "cluster: not safe for maintenance (412)");
}

#[test]
fn the_json_form_leaves_out_what_is_empty() {
    let json = serde_json::to_string(&result("live")).unwrap();
    assert_eq!(json, r#"{"check":"live","healthy":false}"#);
    let full = HealthcheckResult { healthy: true, status_code: 200, duration_ms: 3, server_status: "ok".to_string(), ..result("live") };
    assert_eq!(serde_json::to_string(&full).unwrap(), r#"{"check":"live","healthy":true,"status":200,"durationMs":3,"serverStatus":"ok"}"#);
}

#[test]
fn the_check_of_the_command_line_defaults_to_live_and_rejects_nonsense() {
    assert_eq!(healthcheck_check_name(&healthcheck_args(&[], false)).unwrap(), "live");
    assert_eq!(healthcheck_check_name(&healthcheck_args(&["ready"], false)).unwrap(), "ready");
    assert_eq!(healthcheck_check_name(&healthcheck_args(&["cluster"], true)).unwrap(), "cluster");
    assert!(healthcheck_check_name(&healthcheck_args(&["live", "ready"], false)).unwrap_err().contains("too many arguments"));
    assert!(healthcheck_check_name(&healthcheck_args(&["bogus"], false)).unwrap_err().contains("unknown check \"bogus\""));
    assert!(healthcheck_check_name(&healthcheck_args(&["cluster-read"], true)).unwrap_err().contains("--maintenance applies to the cluster check only"));
}

#[test]
fn an_explicit_url_wins_and_is_reduced_to_scheme_host_and_port() {
    assert_eq!(healthcheck_target("https://node1:9443/some/path?x=1", ":9000", "/none").unwrap(), "https://node1:9443");
    assert_eq!(healthcheck_target("http://node1", ":9000", "/none").unwrap(), "http://node1");
    for invalid in ["ftp://node1:21", "not a url", "http://", "file:///tmp/x"] {
        let error = healthcheck_target(invalid, ":9000", "/none").unwrap_err().to_string();
        assert!(error.contains("invalid --url"), "{invalid}: {error}");
    }
}

#[test]
fn cluster_healthcheck_rejects_an_invalid_target_with_its_default_timeout() {
    let _environment = crate::testkit::Environment::lock();
    let mut args = healthcheck_args(&["cluster"], true);
    args.url = "ftp://node1:21".into();
    assert_eq!(healthcheck_main(crate::testkit::fresh_app(), &GlobalArgs::default(), &args), 1);
}

#[test]
fn a_vendor_name_that_is_not_one_fails_the_command_before_anything_is_probed() {
    let mut environment = crate::testkit::Environment::lock();
    environment.set("VENDOR_COMPAT", "Not A Name");
    assert_eq!(healthcheck_main(crate::testkit::fresh_app(), &GlobalArgs::default(), &healthcheck_args(&["live"], false)), 1);
}

#[test]
fn the_address_selects_the_host_and_the_certificates_select_the_scheme() {
    let certs = std::env::temp_dir().join(format!("s3lite-app-healthcheck-{}", std::process::id()));
    std::fs::create_dir_all(&certs).unwrap();
    let certs_dir = certs.to_str().unwrap();
    assert_eq!(healthcheck_target("", ":9000", certs_dir).unwrap(), "http://127.0.0.1:9000", "an empty host is probed as loopback");
    assert_eq!(healthcheck_target("", "node1:9010", certs_dir).unwrap(), "http://node1:9010");
    assert_eq!(healthcheck_target("", "[::1]:9000", certs_dir).unwrap(), "http://[::1]:9000");

    std::fs::write(certs.join(PUBLIC_CERT_FILE), b"cert").unwrap();
    assert_eq!(healthcheck_target("", ":9000", certs_dir).unwrap(), "http://127.0.0.1:9000", "the key is missing");
    std::fs::write(certs.join(PRIVATE_KEY_FILE), b"key").unwrap();
    assert_eq!(healthcheck_target("", ":9000", certs_dir).unwrap(), "https://127.0.0.1:9000");

    for invalid in ["9000", "a:b:9000", "[::1", "[::1]9000"] {
        let error = healthcheck_target("", invalid, certs_dir).unwrap_err().to_string();
        assert!(error.contains("invalid --address"), "{invalid}: {error}");
    }
    std::fs::remove_dir_all(&certs).unwrap();
}

#[test]
fn host_and_port_are_split_and_joined_like_the_reference_does() {
    assert_eq!(net_split_host_port("node:9000").unwrap(), ("node".to_string(), "9000".to_string()));
    assert_eq!(net_split_host_port(":9000").unwrap(), (String::new(), "9000".to_string()));
    assert_eq!(net_split_host_port("[fe80::1]:9000").unwrap(), ("fe80::1".to_string(), "9000".to_string()));
    assert!(net_split_host_port("node").unwrap_err().to_string().contains("missing port"));
    assert!(net_split_host_port("a:b:c").unwrap_err().to_string().contains("too many colons"));
    assert!(net_split_host_port("[fe80::1").unwrap_err().to_string().contains("missing ']'"));
    assert!(net_split_host_port("[fe80::1]").unwrap_err().to_string().contains("missing port"));
    assert_eq!(net_join_host_port("node", "9000"), "node:9000");
    assert_eq!(net_join_host_port("fe80::1", "9000"), "[fe80::1]:9000");
}

#[test]
fn the_output_follows_the_flags() {
    let healthy = HealthcheckResult { healthy: true, status_code: 200, ..result("live") };
    let unhealthy = HealthcheckResult { status_code: 503, ..result("live") };
    let plain = GlobalArgs::default();
    let quiet = GlobalArgs { quiet: true, ..Default::default() };
    let json = GlobalArgs { json: true, ..Default::default() };
    assert_eq!(healthcheck_output(&healthy, &plain), Some((OutputStream::Stdout, "live: ok (200, 0ms)".to_string())));
    assert_eq!(healthcheck_output(&healthy, &quiet), None, "a quiet command says nothing about success");
    assert_eq!(healthcheck_output(&unhealthy, &quiet), Some((OutputStream::Stderr, "live: unhealthy (503)".to_string())));
    let (stream, text) = healthcheck_output(&unhealthy, &json).unwrap();
    assert_eq!(stream, OutputStream::Stdout, "the JSON document goes to stdout even when unhealthy");
    assert!(text.contains(r#""status":503"#), "{text}");
    // the printing itself
    for (outcome, global) in [(&healthy, &plain), (&healthy, &quiet), (&unhealthy, &plain), (&unhealthy, &json)] {
        print_healthcheck_result(outcome, global);
    }
}

#[test]
fn the_certs_dir_comes_from_the_flag_then_the_default() {
    let app: App = Box::leak(Box::new(AppState::new()));
    let flagged = GlobalArgs { certs_dir: Some("/etc/certs".to_string()), ..Default::default() };
    assert_eq!(healthcheck_certs_dir(app, &flagged), "/etc/certs");
    assert_eq!(healthcheck_certs_dir(app, &GlobalArgs::default()), app.cells.rt.default_certs_dir.get_value());
}

#[tokio::test]
async fn a_client_that_could_not_be_built_is_reported_like_a_server_that_cannot_be_reached() {
    let build_error = reqwest::get("not a url").await.unwrap_err();
    let mut outcome = result("live");
    fetch_probe(Err(build_error), "http://127.0.0.1:1/", &mut outcome).await;
    assert!(!outcome.healthy && !outcome.err.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_command_ends_with_zero_for_a_healthy_server_and_with_one_for_one_that_is_not_there() {
    let _environment = crate::testkit::Environment::lock();
    let (address, server) = serve_once(200, vec![]).await;
    let healthy = HealthcheckArgs { address: ":9000".to_string(), url: address, maintenance: false, timeout: Some(Duration::from_secs(5)), check: vec!["live".to_string()] };
    let app: App = Box::leak(Box::new(AppState::new()));
    assert_eq!(healthcheck_main(app, &GlobalArgs::default(), &healthy), 0);
    server.await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gone = HealthcheckArgs { url: format!("http://{}", listener.local_addr().unwrap()), ..healthy };
    drop(listener);
    assert_eq!(healthcheck_main(app, &GlobalArgs { json: true, ..Default::default() }, &gone), 1);
}

/// Answers one request with `status` and the given headers; returns the address and the request line it saw.
async fn serve_once(status: u16, headers: Vec<(&'static str, &'static str)>) -> (String, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0u8; 4096];
        let read = stream.read(&mut request).await.unwrap();
        let text = String::from_utf8_lossy(&request[..read]).to_string();
        let mut reply = format!("HTTP/1.1 {status} Reply\r\nContent-Length: 0\r\nConnection: close\r\n");
        for (name, value) in headers {
            reply.push_str(&format!("{name}: {value}\r\n"));
        }
        reply.push_str("\r\n");
        stream.write_all(reply.as_bytes()).await.unwrap();
        text.lines().next().unwrap_or_default().to_string()
    });
    (address, server)
}

#[tokio::test]
async fn a_healthy_server_answers_ok_and_the_probe_asks_anonymously_for_the_path_of_the_check() {
    let (address, server) = serve_once(200, vec![]).await;
    let outcome = probe_health(&address, "ready", false, Duration::from_secs(5)).await;
    assert!(outcome.healthy && outcome.err.is_empty(), "{outcome:?}");
    assert_eq!(outcome.status_code, 200);
    assert_eq!(server.await.unwrap(), format!("GET {HEALTH_CHECK_PATH_PREFIX}{HEALTH_CHECK_READINESS_PATH} HTTP/1.1"));
}

#[tokio::test]
async fn an_unhealthy_server_reports_its_quorum_headers_and_the_maintenance_query_is_sent() {
    let headers = vec![
        (xhttp::SRV_SERVER_STATUS.get(), "degraded"),
        (xhttp::SRV_WRITE_QUORUM.get(), "3"),
        (xhttp::SRV_READ_QUORUM.get(), "2"),
        (xhttp::SRV_HEALING_DRIVES.get(), "1"),
    ];
    let (address, server) = serve_once(412, headers).await;
    let outcome = probe_health(&address, "cluster", true, Duration::from_secs(5)).await;
    assert!(!outcome.healthy);
    assert_eq!(
        (outcome.status_code, outcome.server_status.as_str(), outcome.write_quorum.as_str(), outcome.read_quorum.as_str(), outcome.healing_drives.as_str()),
        (412, "degraded", "3", "2", "1")
    );
    assert_eq!(server.await.unwrap(), format!("GET {HEALTH_CHECK_PATH_PREFIX}{HEALTH_CHECK_CLUSTER_PATH}?maintenance=true HTTP/1.1"));
}

#[tokio::test]
async fn a_server_that_cannot_be_reached_is_reported_with_the_error() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let outcome = probe_health(&address, "live", false, Duration::from_secs(5)).await;
    assert!(!outcome.healthy);
    assert!(!outcome.err.is_empty());
    assert_eq!(outcome.line(), format!("live: unreachable ({})", outcome.err));
}

#[tokio::test]
async fn an_unknown_check_probes_the_bare_prefix() {
    let (address, server) = serve_once(404, vec![]).await;
    let outcome = probe_health(&address, "no-such-check", false, Duration::from_secs(5)).await;
    assert_eq!(outcome.status_code, 404);
    assert_eq!(server.await.unwrap(), format!("GET {HEALTH_CHECK_PATH_PREFIX} HTTP/1.1"));
}
