//! The default host answers every hook with its pre-start default, and nothing in the cache touches a disk or panics.
#[path = "it/common.rs"]
mod common;

use common::{ctx, dir, live};
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{DefaultMetacacheHost, DeleteAllSupport, MetacacheHost};
use std::sync::Arc;

#[tokio::test]
async fn the_default_host_answers_safe_defaults_and_the_cache_survives_it() {
    let e = DefaultMetacacheHost;
    let host: Arc<dyn MetacacheHost> = Arc::new(DefaultMetacacheHost);
    let options = |b: &str| ListPathOptions { bucket: b.to_string(), recursive: true, host: Some(host.clone()), ..Default::default() };
    assert!(!e.debug_log());
    assert_eq!(e.sys_dirs().meta(), s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard().meta());
    assert!(!e.object_layer_ready());
    assert_eq!(e.delete_all_support(), DeleteAllSupport::NoObjectLayer);
    let metadata = e.bucket_listing_meta(&ctx(), "b").await;
    assert!(metadata.lifecycle.is_none() && metadata.versioning.is_none() && metadata.replication.config.is_none());
    assert!(e.bucket_versioning("b").await.is_none());
    let mut entry = live("a");
    assert!(!e.trigger_expiry_and_repl(&ctx(), &options("b"), &mut entry), "no lifecycle or replication action before start");
    e.delete_all(&ctx(), "b", "p").await; // a no-op, not a panic

    // the stems that call the hooks do nothing harmful with them
    Metacache { bucket: "b".to_string(), id: "i".to_string(), ..Default::default() }.delete(&ctx(), &e).await;
    let b = new_bucket_metacache("nolayer", true, host.clone()).await;
    let mut o = options("nolayer");
    o.id = "x".to_string();
    o.create = true;
    b.find_cache(o);
    b.delete_all().await;
    assert_eq!(b.mu.read().caches.len(), 1, "without an object layer deleteAll leaves the index alone (Go returns early)");
    let mut lp = options("b");
    lp.lifecycle = Some(std::sync::Arc::new(Default::default()));
    lp.set_bucket_meta(&ctx()).await;
    assert!(lp.lifecycle.is_none());
    let mut entries = MetaCacheEntries(vec![dir("d/"), live("d/x")]).sort();
    let infos = entries.file_infos(&ListScope { host: &e, bucket: "b", prefix: "", delimiter: "/" }).await;
    assert_eq!(infos.len(), 1, "one common prefix");
}
