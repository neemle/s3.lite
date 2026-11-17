//! PORT OF go-src/cmd/bucket-versioning.go (83 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::bucket::versioning;
use crate::internal::logger;

/// BucketVersioningSys - policy subsystem.
pub struct BucketVersioningSys {
    pub meta: BucketMetaSlot,
    /// The runtime facts (the system directory name: its volumes have a fixed versioning configuration).
    pub rt: &'static RuntimeState,
}

impl BucketVersioningSys {
    /// Enabled enabled versioning?
    pub async fn Enabled(&self, bucket: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket).await {
            Ok(vc) => vc,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                // Go would nil-deref here if CriticalIf returned
                unreachable!()
            }
        };
        vc.Enabled()
    }

    /// PrefixEnabled returns true is versioning is enabled at bucket level and if
    /// the given prefix doesn't match any excluded prefixes pattern. This is
    /// part of a s3.lite versioning configuration extension.
    pub async fn PrefixEnabled(&self, bucket: &str, prefix: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket).await {
            Ok(vc) => vc,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                unreachable!()
            }
        };
        vc.PrefixEnabled(prefix)
    }

    /// Suspended suspended versioning?
    pub async fn Suspended(&self, bucket: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket).await {
            Ok(vc) => vc,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                unreachable!()
            }
        };
        vc.Suspended()
    }

    /// PrefixSuspended returns true if the given prefix matches an excluded prefix
    /// pattern. This is part of a s3.lite versioning configuration extension.
    pub async fn PrefixSuspended(&self, bucket: &str, prefix: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket).await {
            Ok(vc) => vc,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                unreachable!()
            }
        };

        vc.PrefixSuspended(prefix)
    }

    /// Get returns stored bucket policy
    pub async fn Get(&self, bucket: &str) -> Result<versioning::Versioning> {
        let sys = self;
        if self.rt.sys_dirs().is_meta_bucket(bucket) {
            return Ok(versioning::Versioning {
                XMLNS: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(),
                ..Default::default()
            });
        }

        let (vcfg, _) = self.meta.GetVersioningConfig(bucket).await?;
        Ok(vcfg.map(|v| (*v).clone()).unwrap_or_default())
    }
}

/// NewBucketVersioningSys - creates new versioning system.
pub fn NewBucketVersioningSysOver(meta: BucketMetaSlot, rt: &'static RuntimeState) -> BucketVersioningSys {
    BucketVersioningSys { meta, rt }
}

// NewBucketVersioningSys - creates the versioning system, reading through the bucket metadata system of the process.
pub fn NewBucketVersioningSys() -> BucketVersioningSys {
    let a = app();
    NewBucketVersioningSysOver(&a.buckets.bucket_metadata_sys, &a.rt)
}
