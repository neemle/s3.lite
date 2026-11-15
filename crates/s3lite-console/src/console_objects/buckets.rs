//! Bucket operations of the object-layer adapter.
use super::layer::{bucket_entry, Layer};
use crate::console::backend::{BackendResult, BucketEntry, MakeBucketReq};
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MakeBucketOptions};

impl Layer {
    pub async fn list_buckets(&self) -> BackendResult<Vec<BucketEntry>> {
        let v = self.obj.ListBuckets(&self.ctx, BucketOptions::default()).await.map_err(|e| self.err(&e))?;
        Ok(v.iter().map(bucket_entry).collect())
    }

    pub async fn bucket_info(&self, name: &str) -> BackendResult<BucketEntry> {
        let b = self.obj.GetBucketInfo(&self.ctx, name, BucketOptions::default()).await.map_err(|e| self.err(&e))?;
        Ok(bucket_entry(&b))
    }

    pub async fn make_bucket(&self, req: &MakeBucketReq) -> BackendResult<()> {
        let opts = MakeBucketOptions { LockEnabled: req.locking, VersioningEnabled: req.versioning, ..Default::default() };
        self.obj.MakeBucket(&self.ctx, &req.name, opts).await.map_err(|e| self.err(&e))
    }

    pub async fn delete_bucket(&self, name: &str) -> BackendResult<()> {
        self.obj.DeleteBucket(&self.ctx, name, DeleteBucketOptions::default()).await.map_err(|e| self.err(&e))
    }

    /// versioned tells whether new writes to the bucket create versions.
    pub async fn versioned(&self, bucket: &str) -> bool {
        match self.obj.GetBucketInfo(&self.ctx, bucket, BucketOptions::default()).await {
            Ok(b) => b.Versioning,
            Err(_) => false,
        }
    }
}
