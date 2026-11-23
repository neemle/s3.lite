//! Applying the dynamic configuration to a running server: what a valid setting changes, and what happens to the settings that
//! cannot be used.
use s3lite_config_svc::{ConfigApplier, new_server_config};
use s3lite_ctx::Ctx;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::settings;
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
use crate::support::TestServer;
use s3lite_services::internal::config;
use std::sync::atomic::Ordering;

fn with_settings(settings: &[&str]) -> config::Config {
    let mut configuration = new_server_config();
    for setting in settings {
        configuration.set_kvs(setting, &config::DEFAULT_KVS.read()).unwrap_or_else(|error| panic!("{setting}: {error}"));
    }
    configuration
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn valid_settings_change_the_running_server() {
    let server = TestServer::start("config-apply").await;
    let (applier, ctx, objects) = (ConfigApplier::new(server.app), Ctx::background(), server.objects());
    let configuration = with_settings(&["scanner speed=slowest alert_excess_versions=5 alert_excess_folders=7", "heal bitrotscan=on max_sleep=2s", "api requests_max=77", "storage_class standard=EC:1"]);

    applier.apply_dynamic_config(&ctx, &*objects, &configuration).await.expect("apply");
    assert_eq!(server.app.scanner.scanner_cycle.load(Ordering::SeqCst), 1_800_000_000_000);
    assert_eq!(server.app.scanner.scanner_excess_object_versions.load(Ordering::SeqCst), 5);
    assert_eq!(server.app.scanner.scanner_excess_folders.load(Ordering::SeqCst), 7);
    assert_eq!(server.app.heal.heal_config.read().bitrot_scan_cycle(), 0, "continuous bitrot scanning");

    applier.apply_dynamic_config_for_sub_sys(&ctx, &*objects, &with_settings(&["heal bitrotscan=off"]), "heal").await.expect("apply one sub-system");
    assert_eq!(server.app.heal.heal_config.read().bitrot_scan_cycle(), -1);
    applier.set_server_config(configuration);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_that_cannot_be_used_are_reported_or_logged_and_never_applied() {
    let server = TestServer::start("config-apply-refused").await;
    let (applier, ctx, objects) = (ConfigApplier::new(server.app), Ctx::background(), server.objects());
    let reported = [
        ("heal", "heal bitrotscan=sometimes"),
        ("scanner", "scanner speed=ludicrous"),
        ("batch", "batch replication_workers_wait=lots"),
        ("ilm", "ilm transition_workers=many"),
        ("compression", "compression allow_encryption=maybe"),
    ];
    for (sub_sys, setting) in reported {
        let result = applier.apply_dynamic_config_for_sub_sys(&ctx, &*objects, &with_settings(&[setting]), sub_sys).await;
        assert!(result.is_err(), "{setting}");
    }
    let logged = [
        ("api", "api requests_max=many"),
        ("drive", "drive max_timeout=forever"),
        ("storage_class", "storage_class standard=EC:99"),
        ("logger_webhook", "logger_webhook:one endpoint=not-a-url"),
        ("audit_webhook", "audit_webhook:one endpoint=not-a-url"),
        ("audit_kafka", "audit_kafka:one brokers=not-a-broker"),
    ];
    for (sub_sys, setting) in logged {
        let result = applier.apply_dynamic_config_for_sub_sys(&ctx, &*objects, &with_settings(&[setting]), sub_sys).await;
        assert!(result.is_ok(), "{setting}: {result:?}");
    }
    assert_eq!(server.app.scanner.scanner_cycle.load(Ordering::SeqCst), 60_000_000_000, "the refused cycle was not applied");
}
