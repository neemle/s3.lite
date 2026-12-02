use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    BucketMetadata, GLOBAL_CONTEXT, ObjectLayer, load_bucket_metadata_parse,
    read_bucket_metadata, repl_log_once_if, utc_now,
};
use s3lite_service_core::cmd::SrDeps;
use anyhow::anyhow;
use std::sync::Arc;
use s3lite_time::Timestamp;

#[cfg(test)]
#[path = "cors_update_tests.rs"]
mod tests;
use crate::site_replication::err_sr::new_cors_replication_state;
use crate::site_replication::cors_replication::{compare_cors_replication_states, local_cors_updated_at};

/// One CORS metadata update of a bucket (one value instead of four arguments).
pub struct CorsUpdate<'a> {
    pub bucket: &'a str,
    pub config_data: Option<Vec<u8>>,
    pub source_updated_at: Timestamp,
    pub local: bool,
}

impl CorsUpdate<'_> {
async fn load_metadata(&self, deps: SrDeps, object_api: &Arc<dyn ObjectLayer>) -> Result<BucketMetadata> {
        if self.local {
            return load_bucket_metadata_parse(deps.app, &GLOBAL_CONTEXT, object_api, self.bucket, true).await;
        }
        match read_bucket_metadata(&GLOBAL_CONTEXT, object_api, self.bucket).await {
            (_, Some(error)) => Err(error),
            (metadata, None) => Ok(metadata),
        }
    }

/// The time stamp the update carries; `None` when the update must not change the metadata.
    fn effective_updated_at(&self, metadata: &BucketMetadata) -> Option<Timestamp> {
        if self.local {
            return Some(local_cors_updated_at(metadata, utc_now()));
        }
        // CreatedAt is the bucket-lineage floor: an event from an older
        // incarnation of the bucket must not change the current one.
        if self.source_updated_at < metadata.created {
            repl_log_once_if(
                &GLOBAL_CONTEXT,
                anyhow!("ignoring CORS event for bucket {} from {:?} before bucket creation at {:?}", self.bucket, self.source_updated_at, metadata.created),
                &format!("cors-event-before-bucket-creation-{}", self.bucket),
                &[],
            );
            return None;
        }
        let local_state = new_cors_replication_state(&metadata.cors_config_xml, metadata.cors_config_updated_at);
        let incoming = new_cors_replication_state(self.config_data.as_deref().unwrap_or(&[]), self.source_updated_at);
        (compare_cors_replication_states(&local_state, &incoming) < 0).then_some(self.source_updated_at)
    }

/// Merges the update into the stored metadata and saves it. The time stamp of the CORS configuration and whether the
    /// metadata was saved.
    pub(super) async fn merge(&self, deps: SrDeps, object_api: &Arc<dyn ObjectLayer>) -> Result<(Timestamp, bool)> {
        let mut metadata = self.load_metadata(deps, object_api).await?;
        let Some(updated_at) = self.effective_updated_at(&metadata) else {
            return Ok((metadata.cors_config_updated_at, false));
        };
        metadata.cors_config_xml = self.config_data.clone().unwrap_or_default();
        metadata.cors_config_updated_at = updated_at;
        deps.bucket_metadata_sys().save_metadata(&GLOBAL_CONTEXT, object_api, &mut metadata).await?;
        Ok((updated_at, true))
    }
}
