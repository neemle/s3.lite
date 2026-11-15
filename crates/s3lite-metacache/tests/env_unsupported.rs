//! An object layer that cannot delete whole prefixes (Go: not a `deleteAllStorager`): the cache logs it as a bug and does not
//! pretend to have deleted anything.
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{set_env, DeleteAllSupport, MetacacheEnv};
use std::sync::atomic::{AtomicUsize, Ordering};

struct NoDelete {
    deletes: AtomicUsize,
}

#[async_trait]
impl MetacacheEnv for NoDelete {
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

static ENV: NoDelete = NoDelete { deletes: AtomicUsize::new(0) };

fn opts(bucket: &str, id: &str) -> listPathOptions {
    listPathOptions { Bucket: bucket.to_string(), ID: id.to_string(), Create: true, Recursive: true, ..Default::default() }
}

#[tokio::test]
async fn nothing_is_deleted_and_the_index_is_kept_when_the_layer_cannot_delete_prefixes() {
    assert!(set_env(&ENV));
    let ctx = Ctx::background();
    metacache { bucket: "b".to_string(), id: "i".to_string(), ..Default::default() }.delete(&ctx).await;
    let b = newBucketMetacache("unsup", true).await;
    b.findCache(opts("unsup", "x"));
    b.deleteAll().await;
    assert_eq!(b.mu.read().caches.len(), 1, "the early return keeps the index (Go parity)");
    b.deleteCache("x").await;
    assert!(b.mu.read().caches.is_empty(), "the entry itself is forgotten");
    assert_eq!(ENV.deletes.load(Ordering::SeqCst), 0, "no delete was issued on an object layer that cannot do it");
}
