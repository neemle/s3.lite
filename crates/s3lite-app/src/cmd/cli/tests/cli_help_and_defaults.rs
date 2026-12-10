use super::*;

// Removes the variables of the environment test, also when it fails.
pub(super) struct UnsetOnDrop<const N: usize>(pub(super) [&'static str; N]);

impl<const N: usize> Drop for UnsetOnDrop<N> {
    fn drop(&mut self) {
        for name in self.0 {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(name) };
        }
    }
}

pub(super) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_long_help_of_a_command_is_found_by_its_name_and_an_unknown_command_has_none() {
    assert!(command_help("s3lite", "server").contains("EXAMPLES:"));
    assert!(command_help("s3lite", "healthcheck").contains("EXIT CODE:"));
    assert_eq!(command_help("s3lite", "no-such-command"), "");
    assert!(!app_binary_name().is_empty());
}

#[test]
fn the_console_directory_is_a_server_flag_with_no_default() {
    assert_eq!(server("server /d --console-dir /site").console_dir.as_deref(), Some("/site"));
    assert_eq!(server("server /d").console_dir, None);
    let global = GlobalArgs::default();
    assert_eq!(StartArgs::server(&global, server("server /d --console-dir /site")).console_dir, "/site");
    assert_eq!(StartArgs::server(&global, server("server /d")).console_dir, "");
}

#[test]
fn boot_arguments_keep_explicit_flags_and_zero_timeout_values() {
    let global = GlobalArgs {
        json: true,
        quiet: true,
        anonymous: true,
        certs_dir: Some("/certificates".to_owned()),
    };
    let server = ServerArgs {
        config: Some("/config/node.yaml".to_owned()),
        address: "127.0.0.1:9100".to_owned(),
        admin_address: Some("127.0.0.1:9101".to_owned()),
        console_dir: Some("/console".to_owned()),
        interface: Some("network-test".to_owned()),
        idle_timeout: Some(Duration::from_secs(9)),
        read_header_timeout: Some(Duration::from_millis(650)),
        conn_user_timeout: Some(Duration::ZERO),
        dns_cache_ttl: Some(Duration::from_secs(17)),
        memlimit: Some("128MiB".to_owned()),
        send_buf_size: Some(16_384),
        recv_buf_size: Some(32_768),
        log_dir: Some("/logs".to_owned()),
        log_size: Some(65_536),
        log_prefix: Some("first-node".to_owned()),
        log_compress: true,
        dirs: vec!["/second".to_owned(), "/first".to_owned()],
    };

    let start = StartArgs::server(&global, server);

    assert!(start.json && start.quiet && start.anonymous);
    assert_eq!(start.certs_dir.as_deref(), Some("/certificates"));
    assert_eq!(start.config, "/config/node.yaml");
    assert_eq!(start.address, "127.0.0.1:9100");
    assert_eq!(start.admin_address, "127.0.0.1:9101");
    assert_eq!(start.console_dir, "/console");
    assert_eq!(start.interface, "network-test");
    assert_eq!(start.idle_timeout, Duration::from_secs(9));
    assert_eq!(start.read_header_timeout, Duration::from_millis(650));
    assert_eq!(start.conn_user_timeout, Duration::ZERO);
    assert_eq!(start.dns_cache_ttl, Duration::from_secs(17));
    assert_eq!(start.memlimit.as_deref(), Some("128MiB"));
    assert_eq!((start.send_buf_size, start.recv_buf_size), (16_384, 32_768));
    assert_eq!(start.log_dir, "/logs");
    assert_eq!(start.log_size, 65_536);
    assert_eq!(start.log_prefix.as_deref(), Some("first-node"));
    assert!(start.log_compress);
    assert_eq!(start.dirs, ["/second", "/first"]);
}

#[test]
fn absent_server_flags_select_default_timeouts_and_leave_optional_features_empty() {
    let server = ServerArgs {
        config: None,
        address: ":9000".to_owned(),
        admin_address: None,
        console_dir: None,
        idle_timeout: None,
        read_header_timeout: None,
        conn_user_timeout: None,
        interface: None,
        dns_cache_ttl: None,
        memlimit: None,
        send_buf_size: None,
        recv_buf_size: None,
        log_dir: None,
        log_size: None,
        log_compress: false,
        log_prefix: None,
        dirs: vec!["/storage".to_owned()],
    };
    let start = StartArgs::server(&GlobalArgs::default(), server);

    assert_eq!(start.conn_user_timeout, Duration::from_secs(600));
    assert_eq!(start.idle_timeout, s3lite_http::internal::http::DEFAULT_IDLE_TIMEOUT);
    assert_eq!(start.read_header_timeout, s3lite_http::internal::http::DEFAULT_READ_HEADER_TIMEOUT);
    assert_eq!(start.dns_cache_ttl, Duration::ZERO);
    assert_eq!((start.send_buf_size, start.recv_buf_size, start.log_size), (4_194_304, 4_194_304, 41_943_040));
    assert!(start.config.is_empty() && start.admin_address.is_empty() && start.console_dir.is_empty());
    assert!(start.interface.is_empty() && start.log_dir.is_empty());
    assert!(start.memlimit.is_none() && start.log_prefix.is_none() && start.certs_dir.is_none());
    assert!(!start.json && !start.quiet && !start.anonymous && !start.log_compress);
    assert_eq!(start.dirs, ["/storage"]);
}

#[test]
fn reference_duration_preserves_fractional_units_and_reports_invalid_cli_values() {
    assert_eq!(nanos_duration("0"), Ok(Duration::ZERO));
    assert_eq!(nanos_duration("1m0.25s"), Ok(Duration::from_millis(60_250)));
    assert_eq!(nanos_duration("1us500ns"), Ok(Duration::from_nanos(1_500)));
    assert_eq!(nanos_duration("-1m").unwrap_err(), r#"time: negative duration "-1m" is not representable"#);
    assert_eq!(nanos_duration("1x").unwrap_err(), r#"time: unknown unit "x" in duration "1x""#);
}
