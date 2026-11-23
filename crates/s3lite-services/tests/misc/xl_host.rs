//! The host of the local drives reads the live state of the node on every call: a change of the state shows in the next answer.
use s3lite_services::admin_types::{TraceInfo, TRACE_STORAGE};
use s3lite_erasure::env::EngineHost;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_pools::RootXlStorageHost;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{AppState, host, settings};
use s3lite_service_core::cmd::hub_ports::{ApiStorageSettings, LifecycleSysHandle, StorageTuning};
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
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn the_mode_switches_of_the_node_are_the_answers_of_the_host() {
    let app = state();
    let host = RootXlStorageHost::of(app);
    let switches = || (host.is_testing(), host.is_cicd(), host.is_erasure_sd(), host.fs_osync());
    assert_eq!(switches(), (false, false, false, false));
    app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
    app.cells.rt.is_erasure_sd.store(true, Ordering::SeqCst);
    app.cells.rt.fso_sync.store(true, Ordering::SeqCst);
    assert_eq!(switches(), (true, true, true, true));
}

#[test]
fn the_numbers_of_the_node_are_read_when_they_are_asked_for() {
    let app = state();
    let host = RootXlStorageHost::of(app);
    app.cells.rt.root_disk_threshold.store(1 << 30, Ordering::SeqCst);
    *app.cells.rt.local_node_name.write() = "node-7:9000".to_string();
    app.cells.cfg.drive_config.write().max_timeout = Duration::from_secs(42);
    assert_eq!(host.root_disk_threshold(), 1 << 30);
    assert_eq!(host.local_node_name(), "node-7:9000");
    assert_eq!(host.drive_max_timeout(), Duration::from_secs(42));
    app.cells.rt.root_disk_threshold.store(5, Ordering::SeqCst);
    assert_eq!(host.root_disk_threshold(), 5, "a later change is seen by the same host");
}

#[test]
fn the_xl_meta_settings_follow_the_node() {
    let app = state();
    let host = RootXlStorageHost::of(app);
    app.cells.rt.version_unix.store(1_700_000_000, Ordering::SeqCst);
    let settings = host.xl_meta_settings();
    assert_eq!(settings.version_unix, 1_700_000_000);
    assert_eq!(settings.max_versions, app.cells.cfg.api_config.get_object_max_versions());
    assert_eq!(host.meta_prefix(), app.cells.rt.meta_prefix());
}

#[test]
fn the_inline_block_and_the_direct_io_come_from_the_configuration() {
    let app = state();
    let host = RootXlStorageHost::of(app);
    assert_eq!(host.inline_block(), 128 * 1024, "the default before the storage class is configured");
    assert_eq!(host.odirect_enabled(), app.cells.cfg.api_config.odirect_enabled());
    assert_eq!(host.drive_active_monitoring(), *app.life.drive_monitoring);
}

#[test]
fn the_scanner_sleeps_unless_it_runs_in_idle_mode() {
    let app = state();
    let host = RootXlStorageHost::of(app);
    assert!(host.scanner_should_sleep());
    app.scanner.scanner_idle_mode.store(1, Ordering::SeqCst);
    assert!(!host.scanner_should_sleep());
}

#[tokio::test]
async fn the_trace_bus_and_the_counters_are_those_of_the_node() {
    let app = state();
    let host = RootXlStorageHost::of(app);
    let (sender, mut receiver) = tokio::sync::mpsc::channel(4);
    app.tele.trace.subscribe(TRACE_STORAGE, sender, tokio_util::sync::CancellationToken::new(), None).expect("subscription");
    host.trace().publish(TraceInfo { trace_type: TRACE_STORAGE, path: "drive/path".to_string(), ..Default::default() });
    let seen = tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await.expect("published").expect("an entry");
    assert_eq!(seen.path, "drive/path");
    assert!(std::ptr::eq(host.os_metrics(), &**app.tele.os_metrics));
}

#[test]
fn byte_buffers_have_the_capacity_asked_for() {
    let host = RootXlStorageHost::of(state());
    assert!(host.get_byte_buffer(4096).capacity() >= 4096);
}
