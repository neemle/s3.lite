//! Items lowered out of `cmd/site_replication_metadata` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use anyhow::anyhow;
use crate::cmd::repl_log_once_if;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::internal::logger;

/// What a log line of the bucket metadata replication tells about one configuration of a bucket.
pub struct ReplicationNote<'note> {
    pub bucket: &'note str,
    pub file: &'note str,
    pub reason: &'note str,
    /// The time stamp the event carries.
    pub source_time: Timestamp,
    /// The creation time of the bucket on this site.
    pub created: Timestamp,
    pub detail: &'note str,
}

pub fn log_bucket_config_replication(ctx: &Ctx, note: ReplicationNote<'_>) {
    let ReplicationNote { bucket, file, reason, source_time, created, detail } = note;
    // LogOnceIf compares error text as well as its key. Keep both stable; changing
    // times and peer errors belong in ReqInfo, not in the error's message.
    let request = logger::ReqInfo { api: "SiteReplicationMetadata".to_string(), bucket_name: bucket.to_string().into(), ..Default::default() };
    request.append_tags("field", file);
    request.append_tags("sourceTime", &source_time.to_rfc3339_nano());
    request.append_tags("created", &created.to_rfc3339_nano());
    request.append_tags("detail", detail);
    repl_log_once_if(&logger::set_req_info(ctx, Arc::new(request)), Some(&anyhow!("{}", "bucket metadata replication: ".to_string() + reason)),
        &("bucket-metadata/".to_string() + bucket + "/" + file + "/" + reason), &[logger::WARNING_KIND]);
}
