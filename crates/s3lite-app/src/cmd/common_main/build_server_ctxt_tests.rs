use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::internal::config;
use s3lite_api::internal::logger;
use std::io::IsTerminal;
use std::sync::atomic::Ordering;
use s3lite_api::internal::color;
use s3lite_api::pkg::console;
use s3lite_api::pkg::env;
use crate::testkit::{fresh_app, Environment};
use s3lite_rt::supervisor::spawn_supervised;
use std::io::BufRead;
use s3lite_api::domain::kernel::units;
use s3lite_api::pkg::net as xnet;
use s3lite_api::s3_client::pkg::set;
use s3lite_api::internal::auth;
use s3lite_api::internal::handlers;
use s3lite_api::internal::kms;
use s3lite_api::kms_go::kes;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_api::pkg::certs;
use std::sync::Mutex;
use crate::cmd::BootError;
use crate::cmd::StartArgs;
use std::time::Duration;
use crate::cmd::common_main::server_ctxt::init_certs_dirs;
use crate::cmd::common_main::server_ctxt::set_server_ctxt_addrs;
use crate::cmd::common_main::server_ctxt::set_server_ctxt_mem_limit;
use super::*;
use crate::testkit::{TempDir};

#[test]
fn an_environment_name_has_no_blank_equal_sign_or_control_character() {
    assert!(is_valid_env_name("S3LITE_ROOT_USER"));
    for invalid in ["", "A B", "A=B", "A\tB", "A\u{7}"] {
        assert!(!is_valid_env_name(invalid), "{invalid:?}");
    }
}

#[test]
fn the_export_prefix_is_removed_only_in_front_of_a_blank() {
    assert_eq!(trim_export_prefix("export A=1"), "A=1");
    assert_eq!(trim_export_prefix("export   A=1"), "A=1");
    assert_eq!(trim_export_prefix("exportA=1"), "exportA=1", "no blank: a name that starts with the word");
    assert_eq!(trim_export_prefix("export"), "export");
    assert_eq!(trim_export_prefix("A=1"), "A=1");
}

#[test]
fn a_line_of_an_environment_file_is_a_pair_a_comment_or_an_error() {
    let entry = pars_env_entry("  export  KEY = value  ").unwrap();
    assert_eq!((entry.key.as_str(), entry.value.as_str(), entry.skip), ("KEY", "value", false));
    assert_eq!(pars_env_entry("A=\"quoted value\"").unwrap().value, "quoted value");
    assert_eq!(pars_env_entry("A='single'").unwrap().value, "single");
    assert_eq!(pars_env_entry("A=\"unbalanced").unwrap().value, "\"unbalanced");
    assert_eq!(pars_env_entry("A=\"").unwrap().value, "\"", "a lone quote stays");
    assert_eq!(pars_env_entry("A=x=y").unwrap().value, "x=y", "only the first equal sign separates");
}

#[test]
fn a_blank_or_comment_line_of_an_environment_file_is_skipped_and_a_malformed_one_is_refused() {
    assert!(pars_env_entry("").unwrap().skip && pars_env_entry("   ").unwrap().skip);
    assert!(pars_env_entry("# a comment").unwrap().skip);
    assert!(pars_env_entry("no equal sign").unwrap_err().to_string().contains("missing '='"));
    assert!(pars_env_entry("A B=1").unwrap_err().to_string().contains("invalid environment variable name"));
    assert!(pars_env_entry("A=a\0b").unwrap_err().to_string().contains("NUL"));
}

#[test]
fn an_environment_file_is_read_line_by_line() {
    let directory = std::env::temp_dir().join(format!("s3lite-app-envfile-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let good = directory.join("good.env");
    std::fs::write(&good, "# header\n\nexport A=1\nB = \"two words\"\n").unwrap();
    let pairs: Vec<(String, String)> = srv_environ_from_file(good.to_str().unwrap()).unwrap().into_iter().map(|entry| (entry.key, entry.value)).collect();
    assert_eq!(pairs, vec![("A".to_string(), "1".to_string()), ("B".to_string(), "two words".to_string())]);

    let bad = directory.join("bad.env");
    std::fs::write(&bad, "A=1\nbroken line\n").unwrap();
    let error = srv_environ_from_file(bad.to_str().unwrap()).unwrap_err().to_string();
    assert!(error.contains("bad.env:2:") && error.contains("missing '='"), "{error}");

    let unreadable = directory.join("binary.env");
    std::fs::write(&unreadable, [0xff, 0xfe, b'\n']).unwrap();
    let error = srv_environ_from_file(unreadable.to_str().unwrap()).unwrap_err().to_string();
    assert!(error.contains("binary.env"), "{error}");

    assert!(srv_environ_from_file(directory.join("missing.env").to_str().unwrap()).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn the_command_line_flags_select_the_output_mode_and_the_addresses() {
    let start = StartArgs { json: true, quiet: true, anonymous: true, address: ":9100".to_string(), admin_address: ":9101".to_string(), ..Default::default() };
    let mut ctxt = ServerCtxt::default();
    set_server_ctxt_addrs(&start, &mut ctxt);
    assert_eq!((ctxt.json, ctxt.quiet, ctxt.anonymous, ctxt.addr.as_str(), ctxt.admin_addr.as_str()), (true, true, true, ":9100", ":9101"));
}

#[test]
fn the_console_directory_of_the_command_line_goes_to_the_context() {
    let start = StartArgs { console_dir: "/site".to_string(), ..Default::default() };
    let mut ctxt = ServerCtxt::default();
    set_server_ctxt_addrs(&start, &mut ctxt);
    assert_eq!(ctxt.console_dir, "/site");
}

#[test]
fn the_memory_limit_is_the_flag_capped_by_the_available_memory() {
    // the available memory changes from one reading to the next: the limits are compared with bounds
    let mut ctxt = ServerCtxt::default();
    set_server_ctxt_mem_limit(&StartArgs::default(), &mut ctxt).unwrap();
    assert!(ctxt.mem_limit > 0, "without a flag the whole memory is the limit");

    set_server_ctxt_mem_limit(&StartArgs { memlimit: Some("1KiB".to_string()), ..Default::default() }, &mut ctxt).unwrap();
    assert_eq!(ctxt.mem_limit, 1024);

    set_server_ctxt_mem_limit(&StartArgs { memlimit: Some("1PiB".to_string()), ..Default::default() }, &mut ctxt).unwrap();
    assert!(ctxt.mem_limit < 1 << 50, "a limit above the memory is capped to it: {}", ctxt.mem_limit);

    assert!(set_server_ctxt_mem_limit(&StartArgs { memlimit: Some("lots".to_string()), ..Default::default() }, &mut ctxt).is_err());
}

fn without_argument_variables() -> Environment {
    let mut environment = Environment::lock();
    for name in ["S3LITE_ARGS", "S3LITE_VOLUMES", "S3LITE_ERASURE_SET_DRIVE_COUNT", "MINIO_ARGS", "MINIO_VOLUMES", "SILO_ARGS", "SILO_VOLUMES"] {
        environment.remove(name);
    }
    environment
}

#[test]
fn the_server_context_takes_the_flags_and_the_arguments() {
    let _environment = without_argument_variables();
    let directory = TempDir::new("ctxt");
    let start = StartArgs {
        certs_dir: Some(directory.join("certs")),
        interface: "eth0".to_string(),
        conn_user_timeout: Duration::from_secs(1),
        idle_timeout: Duration::from_secs(2),
        read_header_timeout: Duration::from_secs(3),
        send_buf_size: 4096,
        recv_buf_size: 8192,
        dirs: vec![directory.join("drive")],
        ..Default::default()
    };
    let mut ctxt = ServerCtxt::default();
    build_server_ctxt(&start, &mut ctxt).unwrap();
    assert!(ctxt.strict_s3_compat);
    assert_eq!((ctxt.certs_dir.clone(), ctxt.certs_dir_set), (directory.join("certs"), true));
    assert_eq!((ctxt.interface.as_str(), ctxt.send_buf_size, ctxt.recv_buf_size), ("eth0", 4096, 8192));
    assert_eq!((ctxt.user_timeout, ctxt.idle_timeout, ctxt.read_header_timeout), (Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(3)));
    assert_eq!(ctxt.layout.pools.len(), 1);

    let without_certs_dir = StartArgs { certs_dir: None, ..start.clone() };
    let mut ctxt = ServerCtxt::default();
    build_server_ctxt(&without_certs_dir, &mut ctxt).unwrap();
    assert!(!ctxt.certs_dir_set);
}

#[test]
fn the_server_context_can_come_from_a_config_file_and_every_failure_is_a_boot_error() {
    let _environment = without_argument_variables();
    let directory = TempDir::new("ctxt-file");
    let drive = directory.join("drive");
    let config = directory.join("config.yaml");
    std::fs::write(&config, format!("version: v1
pools:
  - - {drive}
")).unwrap();
    let mut ctxt = ServerCtxt::default();
    build_server_ctxt(&StartArgs { config: config.clone(), ..Default::default() }, &mut ctxt).unwrap();
    assert_eq!(ctxt.layout.pools.len(), 1);

    let missing = StartArgs { config: directory.join("missing.yaml"), ..Default::default() };
    assert!(build_server_ctxt(&missing, &mut ServerCtxt::default()).unwrap_err().to_string().starts_with("Unable to prepare the list of endpoints"));
    let bad_limit = StartArgs { memlimit: Some("lots".to_string()), ..Default::default() };
    assert!(build_server_ctxt(&bad_limit, &mut ServerCtxt::default()).unwrap_err().to_string().starts_with("Unable to prepare the list of endpoints"));
    assert!(matches!(build_server_ctxt(&StartArgs::default(), &mut ServerCtxt::default()).unwrap_err(), BootError::Usage(_)));
    let bad_drives = StartArgs { dirs: vec!["relative/{1...x}".to_string()], ..Default::default() };
    assert!(build_server_ctxt(&bad_drives, &mut ServerCtxt::default()).is_err());
}

#[test]
fn the_dns_cache_is_refreshed_as_often_as_asked_else_by_the_kind_of_deployment() {
    assert_eq!(dns_refresh_interval(Duration::from_secs(5), true), Duration::from_secs(5));
    assert_eq!(dns_refresh_interval(Duration::ZERO, true), Duration::from_secs(30));
    assert_eq!(dns_refresh_interval(Duration::ZERO, false), Duration::from_mins(10));
}

#[tokio::test(start_paused = true)]
async fn the_dns_cache_refresh_runs_every_interval_until_it_is_cancelled() {
    let cancel = tokio_util::sync::CancellationToken::new();
    let task = tokio::spawn(refresh_dns_cache(Duration::from_secs(10), cancel.clone()));
    tokio::time::sleep(Duration::from_secs(35)).await;
    assert!(!task.is_finished());
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("the refresh ends when it is cancelled").unwrap();
}

#[tokio::test]
async fn the_dns_cache_refresh_of_the_server_ends_with_the_process_context() {
    // the supervised task is only started: the context of the process is never cancelled by a test
    run_dns_cache(&StartArgs { dns_cache_ttl: Duration::from_secs(3600), ..Default::default() });
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[test]
fn the_common_arguments_set_the_logger_the_address_and_the_directories() {
    let mut environment = Environment::lock();
    let app = fresh_app();
    let directory = TempDir::new("common-args");
    environment.set("HOME", &directory.join("home"));
    let ctxt = ServerCtxt { addr: "127.0.0.1:0".to_string(), certs_dir: directory.join("certs"), json: true, quiet: true, anonymous: true, ..Default::default() };
    handle_common_args(app, ctxt).unwrap();
    assert!(app.cells.rt.dynamic_api_port.load(std::sync::atomic::Ordering::SeqCst), "port 0 selects a free port");
    assert_ne!(*app.cells.rt.srv_port.read(), "0");
    assert_eq!(*app.cells.rt.srv_host.read(), "127.0.0.1");
    assert_eq!(app.cells.rt.certs_dir.read().get_value(), directory.join("certs"));
    assert!(std::path::Path::new(&app.cells.rt.certs_ca_dir.read().get_value()).is_dir());

    let fixed = fresh_app();
    handle_common_args(fixed, ServerCtxt { addr: "127.0.0.1:9555".to_string(), certs_dir: directory.join("certs2"), ..Default::default() }).unwrap();
    assert_eq!(*fixed.cells.rt.srv_port.read(), "9555");
    assert!(!fixed.cells.rt.dynamic_api_port.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn the_default_certs_directory_is_used_when_the_context_names_none() {
    let _environment = Environment::lock();
    let app = fresh_app();
    init_certs_dirs(app, "").unwrap();
    assert_eq!(app.cells.rt.certs_dir.read().get_value(), app.cells.rt.default_certs_dir.get_value());
}

#[test]
fn a_directory_that_cannot_be_created_is_a_boot_error() {
    let directory = TempDir::new("blocked-dirs");
    let blocked = directory.join("blocked");
    std::fs::write(&blocked, "a file").unwrap();
    let inside = format!("{blocked}/inside");
    let app = fresh_app();
    assert!(init_certs_dirs(app, &inside).unwrap_err().to_string().starts_with("Unable to initialize the certs directory"));
    let error = handle_common_args(fresh_app(), ServerCtxt { addr: "127.0.0.1:9556".to_string(), certs_dir: inside, ..Default::default() }).unwrap_err();
    assert!(error.to_string().starts_with("Unable to initialize the certs directory"), "{error}");
}

#[test]
fn a_config_directory_has_a_name_and_is_made_absolute() {
    assert!(new_config_dir("").unwrap_err().to_string().contains("cannot be empty"));
    let directory = TempDir::new("config-dir");
    let created = new_config_dir(&directory.join("nested/dir")).unwrap();
    assert!(std::path::Path::new(&created.get_value()).is_dir());
    let blocked = directory.join("file");
    std::fs::write(&blocked, "x").unwrap();
    assert!(new_config_dir(&format!("{blocked}/sub")).unwrap_err().to_string().contains("unable to create the directory"));
}
