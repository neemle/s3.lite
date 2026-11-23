use crate::cmd::*;
use s3lite_api::pkg::env;
use std::sync::atomic::Ordering;
use s3lite_api::internal::config::notify;
use s3lite_api::internal::handlers;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::ioutil as xioutil;
use s3lite_api::internal::logger;
use s3lite_api::pkg::certs;
use crate::testkit::{fresh_app, Environment, TempDir};
use s3lite_time::Timestamp;
use std::io::Write as _;
use s3lite_api::s3_client::pkg::set;
use crate::testkit::{};
use std::future::Future;
use anyhow::anyhow;
use crate::testkit::{RecordedExits};
use std::time::Duration;
use s3lite_types::cmd::EndpointCtx;
use s3lite_types::reloc::layout::PoolDisksLayout;
use crate::cmd::BootError;
use crate::cmd::StartArgs;
use s3lite_api::internal::config;
use super::*;

fn without_argument_variables() -> Environment {
    let mut environment = Environment::lock();
    for name in ["S3LITE_ARGS", "S3LITE_VOLUMES", "MINIO_ARGS", "MINIO_VOLUMES", "SILO_ARGS", "SILO_VOLUMES"] {
        environment.remove(name);
    }
    environment
}

#[test]
fn the_flags_of_the_common_configuration_replace_the_context_only_where_they_are_set() {
    let mut ctxt = ServerCtxt { addr: ":9000".to_string(), certs_dir: "/default/certs".to_string(), ..Default::default() };
    config_common_to_srv_ctx(config::ServerConfigCommon { root_user: "root".to_string(), root_pwd: "secret-pass".to_string(), ..Default::default() }, &mut ctxt);
    assert_eq!((ctxt.root_user.as_str(), ctxt.root_pwd.as_str(), ctxt.addr.as_str(), ctxt.certs_dir.as_str(), ctxt.certs_dir_set), ("root", "secret-pass", ":9000", "/default/certs", false));
    config_common_to_srv_ctx(
        config::ServerConfigCommon { addr: ":9100".to_string(), certs_dir: "/etc/certs".to_string(), ..Default::default() },
        &mut ctxt,
    );
    assert_eq!((ctxt.addr.as_str(), ctxt.certs_dir.as_str(), ctxt.certs_dir_set), (":9100", "/etc/certs", true));
}

#[test]
fn the_drive_arguments_come_from_the_command_line_when_no_variable_names_them() {
    let _environment = without_argument_variables();
    let start = StartArgs { dirs: vec!["/tmp/d1".to_string(), "/tmp/d2".to_string()], ..Default::default() };
    assert_eq!(server_cmd_args(&start).unwrap(), vec!["/tmp/d1", "/tmp/d2"]);
}

#[test]
fn the_arguments_variable_wins_over_the_volumes_variable_and_the_command_line() {
    let mut environment = without_argument_variables();
    let start = StartArgs { dirs: vec!["/tmp/d1".to_string()], ..Default::default() };
    environment.set("S3LITE_VOLUMES", "/vol/a /vol/b");
    assert_eq!(server_cmd_args(&start).unwrap(), vec!["/vol/a", "/vol/b"]);
    environment.set("S3LITE_ARGS", "/arg/a\t/arg/b  /arg/c");
    assert_eq!(server_cmd_args(&start).unwrap(), vec!["/arg/a", "/arg/b", "/arg/c"]);
}

#[test]
fn a_command_line_without_drives_or_asking_for_help_is_a_usage_error() {
    let _environment = without_argument_variables();
    for dirs in [Vec::new(), vec!["help".to_string()]] {
        match server_cmd_args(&StartArgs { dirs, ..Default::default() }).unwrap_err() {
            BootError::Usage(help) => assert!(help.contains("EXAMPLES:") && help.contains("s3lite server"), "{help}"),
            other => panic!("{other}"),
        }
    }
}

#[test]
fn a_variable_that_cannot_be_read_names_itself_in_the_error() {
    let mut environment = without_argument_variables();
    // a value that is fetched from a web server that is not there
    environment.set("S3LITE_ARGS", "env://http://127.0.0.1:1/arguments");
    let error = server_cmd_args(&StartArgs::default()).unwrap_err().to_string();
    assert!(error.contains("Unable to validate passed arguments in S3LITE_ARGS:"), "{error}");
}
