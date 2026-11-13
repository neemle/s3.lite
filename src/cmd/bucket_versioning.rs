//! PORT OF go-src/cmd/bucket-versioning.go (83 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;
use crate::internal::bucket::versioning;
use crate::internal::logger;

/// BucketVersioningSys - policy subsystem.
#[derive(Default)]
pub struct BucketVersioningSys {}

impl BucketVersioningSys {
    /// Enabled enabled versioning?
    pub fn Enabled(&self, bucket: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket) {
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
    /// part of a MinIO versioning configuration extension.
    pub fn PrefixEnabled(&self, bucket: &str, prefix: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket) {
            Ok(vc) => vc,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                unreachable!()
            }
        };
        vc.PrefixEnabled(prefix)
    }

    /// Suspended suspended versioning?
    pub fn Suspended(&self, bucket: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket) {
            Ok(vc) => vc,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                unreachable!()
            }
        };
        vc.Suspended()
    }

    /// PrefixSuspended returns true if the given prefix matches an excluded prefix
    /// pattern. This is part of a MinIO versioning configuration extension.
    pub fn PrefixSuspended(&self, bucket: &str, prefix: &str) -> bool {
        let sys = self;
        let vc = match sys.Get(bucket) {
            Ok(vc) => vc,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                unreachable!()
            }
        };

        vc.PrefixSuspended(prefix)
    }

    /// Get returns stored bucket policy
    pub fn Get(&self, bucket: &str) -> Result<versioning::Versioning> {
        let sys = self;
        if bucket == minioMetaBucket || bucket.starts_with(minioMetaBucket) {
            return Ok(versioning::Versioning {
                XMLNS: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(),
                ..Default::default()
            });
        }

        // GetVersioningConfig is async while Get (and its ~60 callers) is sync: bridge with block_in_place + block_on.
        let (vcfg, _) = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(globalBucketMetadataSys.GetVersioningConfig(bucket)))?;
        Ok(vcfg.map(|v| (*v).clone()).unwrap_or_default())
    }
}

/// NewBucketVersioningSys - creates new versioning system.
pub fn NewBucketVersioningSys() -> BucketVersioningSys {
    BucketVersioningSys {}
}
