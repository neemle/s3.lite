//! Items lowered out of `cmd/bucket_versioning` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::HostPorts;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::cmd::BucketMetaSlot;
use anyhow::Result;
use s3lite_bucket_rules::internal::bucket::versioning;
use crate::internal::logger;

/// BucketVersioningSys - policy subsystem.
pub struct BucketVersioningSys {
    pub meta: BucketMetaSlot,
    /// The runtime facts (the system directory name: its volumes have a fixed versioning configuration).
    pub rt: HostPorts<'static>,
}

impl BucketVersioningSys {
    /// Enabled enabled versioning?
    pub async fn enabled(&self, bucket: &str) -> bool {
        let sys = self;
        let vc = match sys.get_value(bucket).await {
            Ok(vc) => vc,
            Err(error) => {
                logger::critical_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                // Go would nil-deref here if CriticalIf returned
                unreachable!()
            }
        };
        vc.enabled()
    }

    /// PrefixEnabled returns true is versioning is enabled at bucket level and if
    /// the given prefix doesn't match any excluded prefixes pattern. This is
    /// part of a s3.lite versioning configuration extension.
    pub async fn prefix_enabled(&self, bucket: &str, prefix: &str) -> bool {
        let sys = self;
        let vc = match sys.get_value(bucket).await {
            Ok(vc) => vc,
            Err(error) => {
                logger::critical_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                unreachable!()
            }
        };
        vc.prefix_enabled(prefix)
    }

    /// Suspended suspended versioning?
    pub async fn suspended(&self, bucket: &str) -> bool {
        let sys = self;
        let vc = match sys.get_value(bucket).await {
            Ok(vc) => vc,
            Err(error) => {
                logger::critical_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                unreachable!()
            }
        };
        vc.suspended()
    }

    /// PrefixSuspended returns true if the given prefix matches an excluded prefix
    /// pattern. This is part of a s3.lite versioning configuration extension.
    pub async fn prefix_suspended(&self, bucket: &str, prefix: &str) -> bool {
        let sys = self;
        let vc = match sys.get_value(bucket).await {
            Ok(vc) => vc,
            Err(error) => {
                logger::critical_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                unreachable!()
            }
        };

        vc.prefix_suspended(prefix)
    }

    /// Get returns stored bucket policy
    pub async fn get_value(&self, bucket: &str) -> Result<versioning::Versioning> {
        let _sys = self;
        if self.rt.node.sys_dirs().is_meta_bucket(bucket) {
            return Ok(versioning::Versioning {
                xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(),
                ..Default::default()
            });
        }

        let (vcfg, _) = self.meta.get_versioning_config(bucket).await?;
        Ok(vcfg.map_or_default(|v| (*v).clone()))
    }
}
