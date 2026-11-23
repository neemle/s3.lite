//! AppState step B, lane 1: the lifecycle gates read the state they are given, not a process-wide accessor. Each test
//! builds its own `AppState` (leaked: the handlers need `&'static`).
use s3lite_services::cmd::{AppState, DataUsageCacheIO, ServiceControlBroadcast};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use std::sync::atomic::Ordering;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn service_freeze_gate_is_per_state_and_counted() {
    let (test_fresh, second_state) = (fresh(), fresh());
    test_fresh.life.freeze_services();
    test_fresh.life.freeze_services();
    assert!(test_fresh.life.service_freeze.read().is_some());
    assert!(second_state.life.service_freeze.read().is_none(), "another state is not frozen");
    test_fresh.life.unfreeze_services();
    assert!(test_fresh.life.service_freeze.read().is_some(), "one unfreeze of two leaves the gate closed");
    test_fresh.life.unfreeze_services();
    assert!(test_fresh.life.service_freeze.read().is_none());
    assert_eq!(test_fresh.life.service_freeze_cnt.load(Ordering::SeqCst), 0);
}
