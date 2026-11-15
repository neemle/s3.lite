//! Before an environment is installed every hook answers its pre-start default, and nothing in the cache touches a disk or
//! panics: this binary never installs one until the end.
#[path = "it/common.rs"]
mod common;

use common::{ctx, dir, live, opts};
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{env, set_env, DeleteAllSupport};

#[tokio::test]
async fn the_pre_start_environment_answers_safe_defaults_and_the_cache_survives_it() {
    let e = env();
    assert!(!e.debug_log());
    assert!(!e.object_layer_ready());
    assert_eq!(e.delete_all_support(), DeleteAllSupport::NoObjectLayer);
    let meta = e.bucket_listing_meta(&ctx(), "b").await;
    assert!(meta.lifecycle.is_none() && meta.versioning.is_none() && meta.replication.Config.is_none());
    assert!(e.bucket_versioning("b").await.is_none());
    let mut entry = live("a");
    assert!(!e.trigger_expiry_and_repl(&ctx(), &opts("b"), &mut entry), "no lifecycle or replication action before start");
    e.delete_all(&ctx(), "b", "p").await; // a no-op, not a panic

    // the stems that call the hooks do nothing harmful with them
    metacache { bucket: "b".to_string(), id: "i".to_string(), ..Default::default() }.delete(&ctx()).await;
    let b = newBucketMetacache("nolayer", true).await;
    let mut o = opts("nolayer");
    o.ID = "x".to_string();
    o.Create = true;
    b.findCache(o);
    b.deleteAll().await;
    assert_eq!(b.mu.read().caches.len(), 1, "without an object layer deleteAll leaves the index alone (Go returns early)");
    let mut lp = opts("b");
    lp.Lifecycle = Some(std::sync::Arc::new(Default::default()));
    lp.setBucketMeta(&ctx()).await;
    assert!(lp.Lifecycle.is_none());
    let mut entries = metaCacheEntries(vec![dir("d/"), live("d/x")]).sort();
    let infos = entries.fileInfos("b", "", "/").await;
    assert_eq!(infos.len(), 1, "one common prefix");

    // the first install wins
    struct First;
    impl s3lite_metacache::MetacacheEnv for First {
        fn debug_log(&self) -> bool {
            true
        }
    }
    static F: First = First;
    assert!(set_env(&F));
    assert!(env().debug_log());
    assert!(!set_env(&F), "a second install is refused");
}
