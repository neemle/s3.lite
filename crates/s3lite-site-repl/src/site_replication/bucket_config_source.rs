use base64::Engine;
use crate::{GLOBAL_CONTEXT, repl_log_once_if};
use anyhow::anyhow;

/// Which site a bucket configuration was read from, for the log of configurations that do not parse.
pub(super) struct BucketConfigSource<'source> {
    pub(super) bucket: &'source str,
    pub(super) deployment_id: &'source str,
}

impl BucketConfigSource<'_> {
pub(super) fn log_invalid(&self, config_type: &str, err: anyhow::Error) {
        repl_log_once_if(
            &GLOBAL_CONTEXT,
            anyhow!("unable to parse {} metadata for bucket {} from site {}: {}", config_type, self.bucket, self.deployment_id, err),
            &format!("site-replication-status-{}-{}-{}", config_type, self.bucket, self.deployment_id),
            &[],
        );
    }

/// Decodes a base64 encoded configuration, logging the failure.
    pub(super) fn decode(&self, config_type: &str, encoded: &str) -> Option<Vec<u8>> {
        match base64::engine::general_purpose::STANDARD.decode(encoded) {
            Ok(document) => Some(document),
            Err(err) => {
                self.log_invalid(config_type, err.into());
                None
            }
        }
    }
}
