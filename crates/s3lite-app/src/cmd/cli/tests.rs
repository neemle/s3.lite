use super::*;

#[test]
fn a_closed_stdout_pipe_reports_the_help_write_error() {
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::process::Command;

    const CHILD: &str = "S3LITE_APP_UNIT_TEST_CLI_PIPE";
    if std::env::var_os(CHILD).is_some() {
        unsafe extern "C" {
            fn dup(fd: i32) -> i32;
            fn dup2(source: i32, destination: i32) -> i32;
        }
        std::io::stdout().flush().unwrap();
        let saved = unsafe { dup(1) };
        assert!(saved >= 0);
        let saved = unsafe { OwnedFd::from_raw_fd(saved) };
        let (writer, reader) = UnixStream::pair().unwrap();
        drop(reader);
        assert_eq!(unsafe { dup2(writer.as_raw_fd(), 1) }, 1);
        let args = vec!["s3lite".to_string(), "--help".to_string()];
        let result = parse("s3lite", &args);
        assert_eq!(unsafe { dup2(saved.as_raw_fd(), 1) }, 1);
        let error = result.err().unwrap();
        assert_eq!(error.kind(), clap::error::ErrorKind::Io);
        assert!(error.to_string().contains("Broken pipe"), "{error}");
        return;
    }

    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cmd::cli::tests::a_closed_stdout_pipe_reports_the_help_write_error", "--nocapture"])
        .env(CHILD, "1")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
}

fn args(text: &str) -> Vec<String> {
    std::iter::once("s3lite").chain(text.split_whitespace()).map(String::from).collect()
}

// The environment is process wide: every parse sees the variables the environment test sets.
fn locked_parse(text: &str) -> Result<Option<Cli>, clap::Error> {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    parse("s3lite", &args(text))
}

fn parsed(text: &str) -> Cli {
    locked_parse(text).expect("parses").expect("not a help text")
}

fn server(text: &str) -> ServerArgs {
    match parsed(text).command {
        Some(Commands::Server(text)) => text,
        other => panic!("not the server command: {other:?}"),
    }
}

#[test]
fn the_default_address_is_the_server_port() {
    assert_eq!(DEFAULT_ADDRESS, format!(":{}", s3lite_api::cmd::GLOBAL_SRV_DEFAULT_PORT));
}

#[test]
fn the_server_command_takes_flags_before_and_after_the_drives() {
    let server_args = server("server /data --address :9100");
    assert_eq!((server_args.dirs, server_args.address), (vec!["/data".to_string()], ":9100".to_string()));
    let server_args = server("server --address :9100 /data1 /data2");
    assert_eq!((server_args.dirs, server_args.address), (vec!["/data1".to_string(), "/data2".to_string()], ":9100".to_string()));
    assert_eq!(server("server /d").address, ":9000");
}

#[test]
fn global_flags_work_before_and_after_the_command() {
    for line in ["--certs-dir /c --json server /d", "server /d --certs-dir /c --json", "-S /c --json server /d"] {
        let cli = parsed(line);
        assert_eq!(cli.global.certs_dir.as_deref(), Some("/c"), "{line}");
        assert!(cli.global.json && !cli.global.quiet, "{line}");
    }
    assert!(locked_parse("server /d -C /legacy").is_err(), "the deprecated flag of the configuration directory is gone");
    assert!(locked_parse("server /d --no-compat").is_err(), "so is the flag of the relaxed S3 compatibility");
}

#[test]
fn the_help_and_version_flags_exist() {
    assert!(parsed("-v").version && parsed("--version").version);
    assert!(locked_parse("--help").unwrap().is_none());
    assert!(locked_parse("server -h").unwrap().is_none());
}

#[test]
fn durations_use_the_go_syntax_and_sizes_are_plain_numbers() {
    let server_args = server("server /d --idle-timeout 1m30s --conn-user-timeout=250ms --send-buf-size 1024");
    assert_eq!(server_args.idle_timeout, Some(Duration::from_secs(90)));
    assert_eq!(server_args.conn_user_timeout, Some(Duration::from_millis(250)));
    assert_eq!(server_args.send_buf_size, Some(1024));
    assert!(locked_parse("server /d --idle-timeout soon").is_err());
}

#[test]
fn start_args_carry_the_defaults_of_the_server() {
    let start_args = StartArgs::server(&GlobalArgs::default(), server("server /d"));
    assert_eq!((start_args.address.as_str(), start_args.dirs.len(), start_args.log_size, start_args.send_buf_size), (":9000", 1, 10 * 4 * 1024 * 1024, 4 * 1024 * 1024));
    assert_eq!(start_args.idle_timeout, s3lite_http::internal::http::DEFAULT_IDLE_TIMEOUT);
    assert_eq!(start_args.dns_cache_ttl, Duration::ZERO, "zero selects the default of runDNSCache");
    assert!(start_args.memlimit.is_none() && start_args.certs_dir.is_none() && start_args.log_prefix.is_none());
}

#[test]
fn a_misspelled_command_is_an_external_command_and_a_bare_call_has_none() {
    match parsed("serve /d").command {
        Some(Commands::External(arguments)) => assert_eq!(arguments, vec!["serve", "/d"]),
        other => panic!("{other:?}"),
    }
    assert!(parsed("").command.is_none());
    assert!(locked_parse("--no-such-flag server").is_err());
}

#[test]
fn the_healthcheck_command_has_its_own_flags_and_the_check_argument() {
    match parsed("healthcheck --address :9010 --maintenance --timeout 3s cluster --json").command {
        Some(Commands::Healthcheck(healthcheck)) => {
            assert_eq!((healthcheck.address.as_str(), healthcheck.maintenance, healthcheck.timeout, healthcheck.check), (":9010", true, Some(Duration::from_secs(3)), vec!["cluster".to_string()]));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn flags_fall_back_to_their_environment_variable_and_an_empty_one_is_absent() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _restore = UnsetOnDrop(["S3LITE_ADDRESS", "S3LITE_LOG_COMPRESS", "S3LITE_IDLE_TIMEOUT", "S3LITE_CONN_USER_TIMEOUT"]);
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ADDRESS", ":9200") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_LOG_COMPRESS", "true") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_IDLE_TIMEOUT", "45s") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_CONN_USER_TIMEOUT", "") };
    let parsed = parse("s3lite", &args("server /d")).expect("parses").expect("not a help text");
    let server_args = match parsed.command {
        Some(Commands::Server(server_args)) => server_args,
        other => panic!("not the server command: {other:?}"),
    };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("S3LITE_ADDRESS") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("S3LITE_LOG_COMPRESS") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("S3LITE_IDLE_TIMEOUT") };
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::remove_var("S3LITE_CONN_USER_TIMEOUT") };
    assert_eq!((server_args.address.as_str(), server_args.log_compress, server_args.idle_timeout), (":9200", true, Some(Duration::from_secs(45))));
    assert_eq!(server_args.conn_user_timeout, None, "an empty variable is not a duration");
}

fn server_address() -> String {
    match parse("s3lite", &args("server /d")).expect("parses").expect("not a help text").command {
        Some(Commands::Server(server_args)) => server_args.address,
        other => panic!("not the server command: {other:?}"),
    }
}

#[test]
fn a_legacy_spelling_of_the_variable_feeds_the_flag_and_the_primary_one_wins() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _restore = UnsetOnDrop(["S3LITE_ADDRESS", "MINIO_ADDRESS", "SILO_ADDRESS"]);
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("SILO_ADDRESS", ":9300") };
    assert_eq!(server_address(), ":9300", "the oldest spelling works");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("MINIO_ADDRESS", ":9301") };
    assert_eq!(server_address(), ":9301", "the upstream spelling beats the oldest one");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ADDRESS", ":9302") };
    assert_eq!(server_address(), ":9302", "the primary spelling wins");
    // FIXME: Audit that the environment access only happens in single-threaded code.
    unsafe { std::env::set_var("S3LITE_ADDRESS", "") };
    assert_eq!(server_address(), ":9301", "an empty primary value does not shadow a legacy one");
}

// Removes the variables of the environment test, also when it fails.
struct UnsetOnDrop<const N: usize>([&'static str; N]);

impl<const N: usize> Drop for UnsetOnDrop<N> {
    fn drop(&mut self) {
        for name in self.0 {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(name) };
        }
    }
}

static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
fn go_duration_preserves_fractional_units_and_reports_invalid_cli_values() {
    assert_eq!(go_duration("0"), Ok(Duration::ZERO));
    assert_eq!(go_duration("1m0.25s"), Ok(Duration::from_millis(60_250)));
    assert_eq!(go_duration("1us500ns"), Ok(Duration::from_nanos(1_500)));
    assert_eq!(go_duration("-1m").unwrap_err(), r#"time: negative duration "-1m" is not representable"#);
    assert_eq!(go_duration("1x").unwrap_err(), r#"time: unknown unit "x" in duration "1x""#);
}
