//! The default host answers every hook with its pre-start default, and nothing in the cache touches a disk or panics.
#[path = "it/common.rs"]
mod common;

use common::{ctx, dir, live};
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::{ListScope, MetaCacheEntries, new_bucket_metacache};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::{DefaultMetacacheHost, DeleteAllSupport, MetacacheHost};
use std::sync::Arc;

#[tokio::test]
async fn the_default_host_answers_safe_defaults_and_the_cache_survives_it() {
    let default_metacache_host = DefaultMetacacheHost;
    let host: Arc<dyn MetacacheHost> = Arc::new(DefaultMetacacheHost);
    let options = |second: &str| ListPathOptions { bucket: second.to_string(), recursive: true, host: Some(host.clone()), ..Default::default() };
    assert!(!default_metacache_host.debug_log());
    assert_eq!(default_metacache_host.sys_dirs().meta(), s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard().meta());
    assert!(!default_metacache_host.object_layer_ready());
    assert_eq!(default_metacache_host.delete_all_support(), DeleteAllSupport::NoObjectLayer);
    let metadata = default_metacache_host.bucket_listing_meta(&ctx(), "b").await;
    assert!(metadata.lifecycle.is_none() && metadata.versioning.is_none() && metadata.replication.config.is_none());
    assert!(default_metacache_host.bucket_versioning("b").await.is_none());
    let mut entry = live("a");
    assert!(!default_metacache_host.trigger_expiry_and_repl(&ctx(), &options("b"), &mut entry), "no lifecycle or replication action before start");
    default_metacache_host.delete_all(&ctx(), "b", "p").await; // a no-op, not a panic

    // the stems that call the hooks do nothing harmful with them
    Metacache { bucket: "b".to_string(), id: "i".to_string(), ..Default::default() }.delete(&ctx(), &default_metacache_host).await;
    let second = new_bucket_metacache("nolayer", true, host.clone()).await;
    let mut list_path_options = options("nolayer");
    list_path_options.id = "x".to_string();
    list_path_options.create = true;
    second.find_cache(list_path_options);
    second.delete_all().await;
    assert_eq!(second.mu.read().caches.len(), 1, "without an object layer deleteAll leaves the index alone (Go returns early)");
    let mut lp = options("b");
    lp.lifecycle = Some(std::sync::Arc::new(Default::default()));
    lp.set_bucket_meta(&ctx()).await;
    assert!(lp.lifecycle.is_none());
    let mut entries = MetaCacheEntries(vec![dir("d/"), live("d/x")]).sort();
    let infos = entries.file_infos(&ListScope { host: &default_metacache_host, bucket: "b", prefix: "", delimiter: "/" }).await;
    assert_eq!(infos.len(), 1, "one common prefix");
}
