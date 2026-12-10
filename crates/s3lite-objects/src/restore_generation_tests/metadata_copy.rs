use super::*;
use s3lite_ports::ports::object::CopySpec;
use std::sync::atomic::{AtomicUsize, Ordering};

fn replica_lookup(pool: ErasureObjects) -> GetObjectInfoFn {
    Arc::new(move |_: Ctx, bucket: String, object: String, options: ObjectOptions| {
        assert!(options.no_lock);
        assert!(options.replication_request);
        let pool = pool.clone();
        Box::pin(async move { pool.get_object_info(&bucket, &object, options).await })
    })
}

/// A replica guard double that only counts the times the copy asked it about the staged bytes.
fn counting_guard(calls: Arc<AtomicUsize>) -> ReplicaContentGuardFn {
    Arc::new(move |_, _, _, _, _| {
        calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    })
}

/// A stored-version lookup double that counts the calls and reads through an unlocked pool lookup.
fn counting_lookup(pool: &ErasureObjects, calls: Arc<AtomicUsize>) -> GetObjectInfoFn {
    let pool = pool.clone();
    Arc::new(move |_: Ctx, bucket: String, object: String, mut options: ObjectOptions| {
        calls.fetch_add(1, Ordering::SeqCst);
        options.no_lock = true;
        let pool = pool.clone();
        Box::pin(async move { pool.get_object_info(&bucket, &object, options).await })
    })
}

// The Object Lock configuration of the bucket, as the overwrite check of a copy reads it.
struct LockOfTheBucket {
    lock_enabled: bool,
}

s3lite_service_core::impl_hub_any!(LockOfTheBucket);

#[async_trait::async_trait]
impl BucketObjectLockQueries for LockOfTheBucket {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<crate::internal::bucket::object::lock::Retention> {
        assert_eq!(bucket, "reports");
        Ok(crate::internal::bucket::object::lock::Retention {
            lock_enabled: self.lock_enabled,
            ..Default::default()
        })
    }
}

mod copy_version_tests;
mod copy_metadata_tests;
mod copy_replica_tests;
