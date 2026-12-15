//! Reads and changes of the IAM cache while another thread holds its lock.
use crate::object::{audit_policy, local_objects, object_store_sys};
use s3lite_iam_store::IAMStoreSys;
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ctx::Ctx;
use std::sync::{Arc, mpsc};
use std::time::Duration;

type Cache = Arc<parking_lot::RwLock<IamCache>>;

/// Holds the cache lock on a thread of its own for a while, long past the patience of a waiting caller.
fn hold_cache(cache: &Cache) -> std::thread::JoinHandle<()> {
    let (acquired, held) = mpsc::channel();
    let owner = cache.clone();
    let holder = std::thread::spawn(move || {
        let _locked = owner.write();
        acquired.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    });
    held.recv_timeout(Duration::from_secs(5)).unwrap();
    holder
}

async fn contend() {
    let (storage, _objects) = local_objects();
    let cache = storage.iam_cache.clone();
    let store: IAMStoreSys = object_store_sys(storage);
    let ctx = Ctx::background();
    store.set_policy(&ctx, "audit", audit_policy()).await.unwrap();

    let holder = hold_cache(&cache);
    assert!(store.get_policy_doc("audit").is_ok(), "the reader waited for the holder");
    holder.join().unwrap();
    let holder = hold_cache(&cache);
    store.delete_policy(&ctx, "audit", false).await.unwrap();
    holder.join().unwrap();
    assert!(store.get_policy_doc("audit").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn contended_cache_access_waits_on_a_multithread_runtime() {
    contend().await;
}

#[tokio::test]
async fn contended_cache_access_waits_on_a_current_thread_runtime() {
    contend().await;
}
