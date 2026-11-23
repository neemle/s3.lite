//! `ConfigApplier` (AppState step B, lane 2): a reload writes the state the applier was given and nothing else, so a
//! test can apply configuration to its own `AppState` without touching, or being touched by, the process state.
use s3lite_ctx::Ctx;
use s3lite_config_svc::{ApplyArgs, ConfigApplier};
use s3lite_config_svc::config_current::init_help;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    AppState, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use s3lite_services::cmd::app_state;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::config;

fn parsed(lines: &[&str]) -> config::Config {
    init_help(AppState::new().host_ports());
    let defaults = config::DEFAULT_KVS.read().clone();
    let mut test_config = config::new();
    for line in lines {
        test_config.set_kvs(line, &defaults).unwrap_or_else(|error| panic!("SetKVS({line}): {error}"));
    }
    test_config
}

fn apply<'a>(ctx: &'a Ctx, server_config: &'a config::Config) -> ApplyArgs<'a> {
    ApplyArgs { ctx, server_config, drive_counts: vec![4], legacy: false }
}

#[tokio::test]
async fn compression_lands_in_the_given_state_only() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let test_config = parsed(&["compression enable=on extensions=.zzz"]);
    ConfigApplier::new(&state).apply_with(&apply(&ctx, &test_config), config::COMPRESSION_SUB_SYS).await.unwrap();
    let got = state.cells.cfg.compress_config.read().clone();
    assert!(got.enabled);
    assert_eq!(got.extensions, vec![".zzz".to_string()]);
}

#[tokio::test]
async fn the_server_config_records_the_applied_sub_system() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let test_config = parsed(&["compression enable=on extensions=.zzz"]);
    let applier = ConfigApplier::new(&state);
    applier.set_server_config(config::new());
    applier.apply_with(&apply(&ctx, &test_config), config::COMPRESSION_SUB_SYS).await.unwrap();
    let stored = state.cells.cfg.server_config.read().clone().expect("server config installed");
    assert_eq!(stored.kv(config::COMPRESSION_SUB_SYS, config::DEFAULT).get_value("extensions"), ".zzz");
}

#[tokio::test]
async fn an_invalid_compression_config_aborts_before_the_server_config_is_touched() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let test_config = parsed(&["compression enable=notabool"]);
    let applier = ConfigApplier::new(&state);
    applier.set_server_config(config::new());
    let before = state.cells.cfg.server_config.read().clone().unwrap();
    let error = applier.apply_with(&apply(&ctx, &test_config), config::COMPRESSION_SUB_SYS).await.unwrap_err();
    assert!(error.to_string().contains("Unable to setup Compression"), "{error}");
    let after = state.cells.cfg.server_config.read().clone().unwrap();
    let key = |server_config: &config::Config| server_config.kv(config::COMPRESSION_SUB_SYS, config::DEFAULT).get_value("enable");
    assert_eq!(key(&before), key(&after));
    assert!(!state.cells.cfg.compress_config.read().enabled);
}

#[tokio::test]
async fn a_soft_error_is_returned_after_the_server_config_was_updated() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let test_config = parsed(&["batch replication_workers_wait=-1s"]);
    let applier = ConfigApplier::new(&state);
    applier.set_server_config(config::new());
    let error = applier.apply_with(&apply(&ctx, &test_config), config::BATCH_SUB_SYS).await.unwrap_err();
    assert!(error.to_string().contains("Unable to apply batch config"), "{error}");
    let stored = state.cells.cfg.server_config.read().clone().unwrap();
    assert_eq!(stored.kv(config::BATCH_SUB_SYS, config::DEFAULT).get_value("replication_workers_wait"), "-1s");
}

#[tokio::test]
async fn a_sub_system_without_a_dynamic_handler_only_records_the_server_config() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let test_config = parsed(&["site name=lane2"]);
    let applier = ConfigApplier::new(&state);
    applier.set_server_config(config::new());
    applier.apply_with(&apply(&ctx, &test_config), config::SITE_SUB_SYS).await.unwrap();
    let stored = state.cells.cfg.server_config.read().clone().unwrap();
    assert_eq!(stored.kv(config::SITE_SUB_SYS, config::DEFAULT).get_value("name"), "lane2");
}

#[tokio::test]
async fn two_appliers_over_two_states_do_not_share_anything() {
    let (app_state, second_app_state) = (AppState::new(), AppState::new());
    let ctx = Ctx::background();
    let test_config = parsed(&["compression enable=on"]);
    ConfigApplier::new(&app_state).apply_with(&apply(&ctx, &test_config), config::COMPRESSION_SUB_SYS).await.unwrap();
    assert!(app_state.cells.cfg.compress_config.read().enabled);
    assert!(!second_app_state.cells.cfg.compress_config.read().enabled);
}
