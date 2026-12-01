use crate::prelude::Result;
use crate::{
    BATCH_JOB_PREFIX, BATCH_JOB_REPLICATE_RESOURCE_S3, BatchJobReplicateV1, ReplState,
    lookup_style,
};
use s3lite_urlkit as url;
use crate::s3_client as s3c;
use crate::s3_client::pkg::credentials;
use crate::batch_handlers::replication_run::remote_endpoint::RemoteEndpoint;

impl BatchJobReplicateV1 {
/// A client for the remote end of the job; its requests name the job in the application info.
    pub fn connect(&self, remote: RemoteEndpoint<'_>, replication: &ReplState, job_id: &str) -> Result<s3c::Core> {
        let parsed = url::parse_text(remote.endpoint)?;
        let credentials = remote.credentials;
        let core = s3c::new_core(
            &parsed.host,
            &s3c::Options {
                creds: credentials::new_static_v4(&credentials.access_key, &credentials.secret_key, &credentials.session_token),
                secure: parsed.scheme == "https",
                transport: replication.instance_transport(),
                bucket_lookup: lookup_style(remote.path_style),
                max_retries: s3c::NO_RETRIES,
                ..Default::default()
            },
        )?;
        core.set_app_info(&format!("s3lite-{BATCH_JOB_PREFIX}"), &format!("{} {}", self.api_version, job_id));
        Ok(core)
    }

/// Whether the source or the target of the job is an S3 service rather than an s3.lite cluster.
    pub fn involves_s3(&self) -> bool {
        self.target.type_ == BATCH_JOB_REPLICATE_RESOURCE_S3 || self.source.type_ == BATCH_JOB_REPLICATE_RESOURCE_S3
    }

/// The prefixes of the source to copy; the whole bucket when the job names none.
    pub fn listing_prefixes(&self) -> Vec<String> {
        let prefixes = self.source.prefix.prefixes();
        if prefixes.is_empty() { vec![String::new()] } else { prefixes }
    }
}

#[cfg(test)]
#[path = "batch_job_replicate_v1_impls_tests.rs"]
mod batch_job_replicate_v1_impls_tests;
