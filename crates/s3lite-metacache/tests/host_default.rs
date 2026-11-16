//! The default host answers every hook with its pre-start default, and nothing in the cache touches a disk or panics.
#[path = "it/common.rs"]
mod common;

use common::{ctx, dir, live};
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{DefaultMetacacheHost, DeleteAllSupport, MetacacheHost};
use std::sync::Arc;

#[tokio::test]
async fn the_default_host_answers_safe_defaults_and_the_cache_survives_it() {
    let e = DefaultMetacacheHost;
    let host: Arc<dyn MetacacheHost> = Arc::new(DefaultMetacacheHost);
    let opts = |b: &str| listPathOptions { Bucket: b.to_string(), Recursive: true, host: Some(host.clone()), ..Default::default() };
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
    metacache { bucket: "b".to_string(), id: "i".to_string(), ..Default::default() }.delete(&ctx(), &e).await;
    let b = newBucketMetacache("nolayer", true, host.clone()).await;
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
    let infos = entries.fileInfos(&ListScope { host: &e, bucket: "b", prefix: "", delimiter: "/" }).await;
    assert_eq!(infos.len(), 1, "one common prefix");
}
