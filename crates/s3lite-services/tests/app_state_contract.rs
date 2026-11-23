//! Contract of the AppState (step A of the AppState migration): the process state is one `AppState` the composition root builds, a
//! fresh one can be built for a test, an uninstalled service is a typed error and never a bare panic string.
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::hub_ports::{ServiceControlBroadcast, StorageTuning, TierLookup};
use s3lite_services::cmd::app_state;
use s3lite_state::NotInitialized;
use s3lite_xl_storage::host::XlStorageHost;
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
use s3lite_testkit::catch_panic;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// A stand-in for the service-freeze gate (the slot holds any `Any`).
struct FakeFreeze(&'static str);

#[test]
fn a_fresh_state_starts_at_the_values_the_statics_had() {
    let app_state = AppState::new();
    assert_eq!(app_state.cells.rt.srv_port.read().as_str(), "9000");
    assert!(app_state.cells.rt.inplace_update_disabled.load(Ordering::SeqCst));
    assert!(!app_state.cells.rt.is_tls.load(Ordering::SeqCst));
    assert_eq!(app_state.cells.rt.version_unix.load(Ordering::SeqCst), 0);
    assert!(app_state.cells.rt.local_node_name.read().is_empty());
    assert_eq!(app_state.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
    assert!(app_state.tiers.tier_config_mgr.is_none());
    assert!(app_state.life.http_server.is_none());
}

#[test]
fn states_do_not_share_anything() {
    let app_state = AppState::new();
    let fresh_app_state = AppState::default();
    app_state.cells.rt.is_tls.store(true, Ordering::SeqCst);
    *app_state.cells.rt.srv_port.write() = "9100".to_string();
    assert!(!fresh_app_state.cells.rt.is_tls.load(Ordering::SeqCst));
    assert_eq!(fresh_app_state.cells.rt.srv_port.read().as_str(), "9000");
}

#[test]
fn a_service_that_is_not_installed_is_a_typed_error() {
    let app_state = AppState::new();
    let error = app_state.tiers.tier_config_mgr.svc_get().err().expect("tier manager is not installed");
    assert!(error.service.contains("TierManagerHandle"), "{}", error.service);
    assert!(error.to_string().contains("not initialized"), "{}", error);
    assert!(app_state.tiers.tier_config_mgr.svc_arc().is_err());
}

#[test]
fn dereferencing_an_uninstalled_service_panics_with_the_typed_payload() {
    let app_state = AppState::new();
    let payload = catch_unwind(AssertUnwindSafe(|| app_state.tiers.tier_config_mgr.empty())).unwrap_err();
    let ni = NotInitialized::from_payload(payload.as_ref()).expect("the payload is NotInitialized, not a string");
    assert!(ni.service.contains("TierManagerHandle"));
    // the shared panic helper only sees a non-string payload
    assert_eq!(catch_panic(|| app_state.tiers.tier_config_mgr.empty()), Err("non-string panic payload".to_string()));
}

#[test]
fn a_partial_state_serves_the_fakes_a_test_installed_and_nothing_else() {
    let state = AppState::builder()
        .with(|state| state.life.service_freeze.svc_set(Some(Arc::new(FakeFreeze("frozen")))))
        .with(|state| state.cells.rt.is_tls.store(true, Ordering::SeqCst))
        .build();
    let frozen = state.life.service_freeze.svc_arc().expect("fake installed");
    assert_eq!(frozen.downcast_ref::<FakeFreeze>().map(|f| f.0), Some("frozen"));
    assert!(state.cells.rt.is_tls.load(Ordering::SeqCst));
    assert!(state.tiers.tier_config_mgr.svc_get().is_err());
    // a replaced fake is visible, the old one stays valid for whoever still holds it
    state.life.service_freeze.svc_set(Some(Arc::new(FakeFreeze("thawed"))));
    assert_eq!(state.life.service_freeze.svc_arc().unwrap().downcast_ref::<FakeFreeze>().map(|f| f.0), Some("thawed"));
    assert_eq!(frozen.downcast_ref::<FakeFreeze>().map(|f| f.0), Some("frozen"));
}
