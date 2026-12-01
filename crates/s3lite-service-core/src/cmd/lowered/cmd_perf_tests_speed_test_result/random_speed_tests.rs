use super::*;

#[test]
fn a_root_benchmark_before_the_server_client_is_ready_returns_a_startup_error() {
    let app = AppState::new();
    app.cells.cfg.api_config.mu.write().root_access = true;
    let host = app.host_ports();

    let error = speed_test_client(host, &app.repl, host, &SpeedTestOpts::default())
        .err()
        .unwrap();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
}

#[test]
fn a_benchmark_using_caller_credentials_does_not_need_the_root_client() {
    let app = AppState::new();
    app.cells.cfg.api_config.mu.write().root_access = false;
    *app.cells.rt.local_node_name.write() = "storage.example.test:9000".into();
    let host = app.host_ports();
    let mut options = SpeedTestOpts::default();
    options.creds.access_key = "benchmark-user".into();
    options.creds.secret_key = "benchmark-password".into();

    assert!(speed_test_client(host, &app.repl, host, &options).is_ok());
}

#[test]
fn a_benchmark_without_a_published_local_endpoint_reports_why_it_cannot_create_a_client() {
    let app = AppState::new();
    app.cells.cfg.api_config.mu.write().root_access = false;
    let host = app.host_ports();

    let error = speed_test_client(host, &app.repl, host, &SpeedTestOpts::default()).err().unwrap();
    let error = s3c::to_error_response(&error);
    assert_eq!(error.code, "InvalidEndpoint");
    assert_eq!(error.message, "Endpoint url cannot be empty");
}
