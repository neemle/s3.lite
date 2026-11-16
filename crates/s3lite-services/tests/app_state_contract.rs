//! Contract of the AppState (step A of the AppState migration): the process state is one `AppState` behind `app()`, a
//! fresh one can be built for a test, an uninstalled service is a typed error and never a bare panic string.
#![allow(non_snake_case)]
use s3lite_services::cmd::*;
use s3lite_testkit::catch_panic;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// A stand-in for the service-freeze gate (the slot holds any `Any`).
struct FakeFreeze(&'static str);

#[test]
fn the_accessor_is_one_constant_address() {
    assert!(std::ptr::eq(app(), app()));
}

#[test]
fn a_fresh_state_starts_at_the_values_the_statics_had() {
    let s = AppState::new();
    assert_eq!(s.rt.srv_port.read().as_str(), "9000");
    assert_eq!(s.rt.srv_console_port.read().as_str(), "13333");
    assert!(s.rt.inplace_update_disabled.load(Ordering::SeqCst));
    assert!(!s.rt.is_tls.load(Ordering::SeqCst));
    assert_eq!(s.rt.version_unix.load(Ordering::SeqCst), 0);
    assert!(s.rt.local_node_name.read().is_empty());
    assert_eq!(s.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
    assert!(s.tiers.tier_config_mgr.is_none());
    assert!(s.life.http_server.is_none());
}

#[test]
fn states_do_not_share_anything() {
    let a = AppState::new();
    let b = AppState::default();
    a.rt.is_tls.store(true, Ordering::SeqCst);
    *a.rt.srv_port.write() = "9100".to_string();
    assert!(!b.rt.is_tls.load(Ordering::SeqCst));
    assert_eq!(b.rt.srv_port.read().as_str(), "9000");
}

#[test]
fn a_service_that_is_not_installed_is_a_typed_error() {
    let s = AppState::new();
    let err = s.tiers.tier_config_mgr.svc_get().err().expect("tier manager is not installed");
    assert!(err.service.contains("TierConfigMgr"), "{}", err.service);
    assert!(err.to_string().contains("not initialized"), "{}", err);
    assert!(s.tiers.tier_config_mgr.svc_arc().is_err());
}

#[test]
fn dereferencing_an_uninstalled_service_panics_with_the_typed_payload() {
    let s = AppState::new();
    let payload = catch_unwind(AssertUnwindSafe(|| s.tiers.tier_config_mgr.Empty())).unwrap_err();
    let ni = NotInitialized::from_payload(payload.as_ref()).expect("the payload is NotInitialized, not a string");
    assert!(ni.service.contains("TierConfigMgr"));
    // the shared panic helper only sees a non-string payload
    assert_eq!(catch_panic(|| s.tiers.tier_config_mgr.Empty()), Err("non-string panic payload".to_string()));
}

#[test]
fn a_partial_state_serves_the_fakes_a_test_installed_and_nothing_else() {
    let s = AppState::builder()
        .with(|s| s.life.service_freeze.svc_set(Some(Arc::new(FakeFreeze("frozen")))))
        .with(|s| s.rt.is_tls.store(true, Ordering::SeqCst))
        .build();
    let frozen = s.life.service_freeze.svc_arc().expect("fake installed");
    assert_eq!(frozen.downcast_ref::<FakeFreeze>().map(|f| f.0), Some("frozen"));
    assert!(s.rt.is_tls.load(Ordering::SeqCst));
    assert!(s.tiers.tier_config_mgr.svc_get().is_err());
    // a replaced fake is visible, the old one stays valid for whoever still holds it
    s.life.service_freeze.svc_set(Some(Arc::new(FakeFreeze("thawed"))));
    assert_eq!(s.life.service_freeze.svc_arc().unwrap().downcast_ref::<FakeFreeze>().map(|f| f.0), Some("thawed"));
    assert_eq!(frozen.downcast_ref::<FakeFreeze>().map(|f| f.0), Some("frozen"));
}
