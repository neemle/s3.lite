//! Step B of the AppState migration, bucket metadata lane: the per-config views and the bucket metadata system read the
//! slot and the notification context they were constructed over, not the state of another system.
use s3lite_bucket_meta::bucket_metadata_sys::new_bucket_metadata_sys_over;
use s3lite_bucket_meta::bucket_versioning::new_bucket_versioning_sys_over;
use s3lite_bucket_rules::domain::bucket_rules::versioning;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    AppState, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_state::NotInitialized;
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
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

fn leaked_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn run<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

#[test]
fn the_bucket_metadata_system_reports_to_the_notification_context_it_was_given() {
    let state = leaked_state();
    let sys = new_bucket_metadata_sys_over(state, SysDirs::standard());
    assert!(std::ptr::eq(sys.notify, &state.notify));
    assert!(!std::ptr::eq(sys.notify, &leaked_state().notify));
}

#[test]
fn a_view_reads_the_slot_it_was_given_and_never_the_process_slot() {
    let state = leaked_state();
    state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(new_bucket_metadata_sys_over(state, SysDirs::standard()))));
    let versioning = new_bucket_versioning_sys_over(&state.buckets.bucket_metadata_sys, state.host_ports());
    // the process has no object layer: the bucket's configuration cannot be loaded, the answer is an error, not a panic
    assert!(run(versioning.get_value("a-bucket")).is_err());
    // another state's slot was never touched
    assert!(leaked_state().buckets.bucket_metadata_sys.svc_get().is_err());

    // a view over an empty slot names the missing service even when another state has one installed
    let (other, installed) = (leaked_state(), leaked_state());
    installed.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(new_bucket_metadata_sys_over(installed, SysDirs::standard()))));
    let versioning = new_bucket_versioning_sys_over(&other.buckets.bucket_metadata_sys, other.host_ports());
    let payload = catch_unwind(AssertUnwindSafe(|| run(versioning.get_value("a-bucket")))).unwrap_err();
    let ni = NotInitialized::from_payload(payload.as_ref()).expect("a typed NotInitialized payload");
    assert!(ni.service.contains("BucketMetadataHandle"), "{}", ni.service);
}

#[test]
fn the_system_buckets_need_no_bucket_metadata() {
    let state = leaked_state();
    let versioning = new_bucket_versioning_sys_over(&state.buckets.bucket_metadata_sys, state.host_ports());
    let vc = run(versioning.get_value(state.cells.rt.sys_dirs().meta())).expect("the system bucket has a fixed versioning config");
    assert!(!vc.enabled());
}
