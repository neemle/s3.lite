use s3lite_iam_store::admin_types;
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use super::store_workflows::initialized_store;

// The revision protocol serializes compare-and-write across nodes with an etcd lease lock.
// When the lock cannot be taken the write must stop before the stored record is even read.

#[tokio::test]
async fn an_etcd_revision_write_reports_the_failure_of_its_lock() {
    let (backend, kv) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    *kv.lock_failure.lock().unwrap() = Some(std::io::ErrorKind::WouldBlock);

    let error = store.add_user(&ctx, "reader", admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }).await.unwrap_err();

    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::WouldBlock, "{error:#}");
    assert!(!store.rlock().iam_users_map.contains_key("reader"), "the refused account is not cached");
    assert_eq!(kv.writes.load(Ordering::Relaxed), 0, "nothing reached etcd");
}
