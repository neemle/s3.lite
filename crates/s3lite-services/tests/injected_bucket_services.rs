//! Step B of the AppState migration, bucket metadata lane: the per-config views and the bucket metadata system read the
//! slot and the notification context they were constructed over, not the state of another system.
#![allow(non_snake_case)]
use s3lite_services::cmd::*;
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
    let st = leaked_state();
    let sys = NewBucketMetadataSysOver(st, SysDirs::standard());
    assert!(std::ptr::eq(sys.notify, &st.notify));
    assert!(!std::ptr::eq(sys.notify, &leaked_state().notify));
}

#[test]
fn a_view_reads_the_slot_it_was_given_and_never_the_process_slot() {
    let st = leaked_state();
    st.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(NewBucketMetadataSysOver(st, SysDirs::standard()))));
    let versioning = NewBucketVersioningSysOver(&st.buckets.bucket_metadata_sys, &st.rt);
    // the process has no object layer: the bucket's configuration cannot be loaded, the answer is an error, not a panic
    assert!(run(versioning.Get("a-bucket")).is_err());
    // another state's slot was never touched
    assert!(leaked_state().buckets.bucket_metadata_sys.svc_get().is_err());

    // a view over an empty slot names the missing service even when another state has one installed
    let (other, installed) = (leaked_state(), leaked_state());
    installed.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(NewBucketMetadataSysOver(installed, SysDirs::standard()))));
    let versioning = NewBucketVersioningSysOver(&other.buckets.bucket_metadata_sys, &other.rt);
    let payload = catch_unwind(AssertUnwindSafe(|| run(versioning.Get("a-bucket")))).unwrap_err();
    let ni = NotInitialized::from_payload(payload.as_ref()).expect("a typed NotInitialized payload");
    assert!(ni.service.contains("BucketMetadataSys"), "{}", ni.service);
}

#[test]
fn the_system_buckets_need_no_bucket_metadata() {
    let st = leaked_state();
    let versioning = NewBucketVersioningSysOver(&st.buckets.bucket_metadata_sys, &st.rt);
    let vc = run(versioning.Get(st.rt.sys_dirs().meta())).expect("the system bucket has a fixed versioning config");
    assert!(!vc.Enabled());
}
