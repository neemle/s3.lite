//! `metacacheManager::deleteAll` empties every bucket index of the process-wide manager: its own binary so that it does not
//! race with the tests that share the manager.
#[path = "it/common.rs"]
mod common;

use common::{ctx, env, host, manager, opts};
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::*;

#[tokio::test]
async fn delete_all_wipes_every_bucket_and_forgets_them() {
    let e = env();
    let m = manager().clone();
    for bucket in ["mda-1", "mda-2"] {
        let b = m.get_bucket(&ctx(), bucket).await;
        let mut o = opts(bucket);
        o.id = "id".to_string();
        o.create = true;
        b.find_cache(o);
    }
    m.delete_all().await;
    let deleted: Vec<String> = e.deleted.lock().unwrap().iter().map(|(_, p)| p.clone()).collect();
    for bucket in ["mda-1", "mda-2"] {
        let prefix = metacache_prefix_for_id(bucket, "/");
        assert!(deleted.iter().filter(|p| **p == prefix).count() >= 2, "created with cleanup, then deleted again: {prefix} in {deleted:?}");
    }
    // the buckets are gone from the manager: updates are refused
    let u = Metacache { id: "id".to_string(), bucket: "mda-1".to_string(), ..Default::default() };
    assert!(m.update_cache_entry(u).await.is_err());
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
