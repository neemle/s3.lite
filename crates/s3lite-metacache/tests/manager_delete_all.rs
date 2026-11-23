//! `metacacheManager::deleteAll` empties every bucket index of the process-wide manager: its own binary so that it does not
//! race with the tests that share the manager.
#[path = "it/common.rs"]
mod common;

use common::{ctx, env, host, manager, opts};
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::{MetacacheManager, metacache, metacache_manager};
use s3lite_metacache::cmd::metacache_set::metacache_prefix_for_id;
use s3lite_metacache::host::MetacacheHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

#[tokio::test]
async fn delete_all_wipes_every_bucket_and_forgets_them() {
    let fake_env = env();
    let metacache_manager = manager().clone();
    for bucket in ["mda-1", "mda-2"] {
        let test_bucket = metacache_manager.get_bucket(&ctx(), bucket).await;
        let mut list_path_options = opts(bucket);
        list_path_options.id = "id".to_string();
        list_path_options.create = true;
        test_bucket.find_cache(list_path_options);
    }
    metacache_manager.delete_all().await;
    let deleted: Vec<String> = fake_env.deleted.lock().unwrap().iter().map(|(_, path)| path.clone()).collect();
    for bucket in ["mda-1", "mda-2"] {
        let prefix = metacache_prefix_for_id(bucket, "/");
        assert!(deleted.iter().filter(|path| **path == prefix).count() >= 2, "created with cleanup, then deleted again: {prefix} in {deleted:?}");
    }
    // the buckets are gone from the manager: updates are refused
    let metacache = Metacache { id: "id".to_string(), bucket: "mda-1".to_string(), ..Default::default() };
    assert!(metacache_manager.update_cache_entry(metacache).await.is_err());
}

#[tokio::test]
async fn a_manager_that_is_first_asked_to_delete_a_bucket_or_everything_starts_up_then() {
    // a manager of its own: the first call of any kind is the one that starts the saver
    let first = MetacacheManager::new(host());
    first.delete_bucket_cache("never-seen").await;
    let second = MetacacheManager::new(host());
    second.delete_all().await;
    assert!(second.get_bucket(&ctx(), "after").await.bucket == "after");
}
