//! An object layer that cannot delete whole prefixes (Go: not a `deleteAllStorager`): the cache logs it as a bug and does not
//! pretend to have deleted anything.
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{DeleteAllSupport, MetacacheHost};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct NoDelete {
    deletes: AtomicUsize,
}

#[async_trait]
impl MetacacheHost for NoDelete {
    fn object_layer_ready(&self) -> bool {
        true
    }
    fn delete_all_support(&self) -> DeleteAllSupport {
        DeleteAllSupport::Unsupported
    }
    async fn delete_all(&self, _ctx: &Ctx, _bucket: &str, _prefix: &str) {
        self.deletes.fetch_add(1, Ordering::SeqCst);
    }
}


fn opts(bucket: &str, id: &str) -> ListPathOptions {
    ListPathOptions { bucket: bucket.to_string(), id: id.to_string(), create: true, recursive: true, ..Default::default() }
}

#[tokio::test]
async fn nothing_is_deleted_and_the_index_is_kept_when_the_layer_cannot_delete_prefixes() {
    let host = Arc::new(NoDelete { deletes: AtomicUsize::new(0) });
    let ctx = Ctx::background();
    Metacache { bucket: "b".to_string(), id: "i".to_string(), ..Default::default() }.delete(&ctx, &*host).await;
    let bucket_metacache = new_bucket_metacache("unsup", true, host.clone()).await;
    bucket_metacache.find_cache(opts("unsup", "x"));
    bucket_metacache.delete_all().await;
    assert_eq!(bucket_metacache.mu.read().caches.len(), 1, "the early return keeps the index (Go parity)");
    bucket_metacache.delete_cache("x").await;
    assert!(bucket_metacache.mu.read().caches.is_empty(), "the entry itself is forgotten");
    assert_eq!(host.deletes.load(Ordering::SeqCst), 0, "no delete was issued on an object layer that cannot do it");
}
