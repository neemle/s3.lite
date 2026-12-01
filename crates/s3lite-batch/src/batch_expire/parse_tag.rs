use crate::prelude::{Error, Result};
use crate::{
    AppState, BatchJobInfoRef, BatchJobKV, BatchJobRequest, ObjectLayer, ObjectLocked,
    batch_unavailable,
};
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use crate::s3_client::pkg::tags;

/// The tags of an encoded tag string as a map, or `None` when the string does not parse.
pub fn parse_tag_map(encoded: &str) -> Option<HashMap<String, String>> {
    if encoded.is_empty() {
        return Some(HashMap::new());
    }
    tags::parse_object_tags(encoded).ok().map(|parsed| parsed.to_map())
}

/// Whether every filter matches one of the key/value `pairs`.
pub(super) fn every_filter_matches<'a>(filters: &[BatchJobKV], pairs: impl Iterator<Item = (&'a String, &'a String)> + Clone) -> bool {
    filters.iter().all(|filter| pairs.clone().any(|(key, value)| filter.match_(&BatchJobKV { key: key.clone(), value: value.clone(), ..Default::default() })))
}

// isErrObjectLocked reports a version that Object Lock protects.
pub fn is_err_object_locked(err: &Error) -> bool {
    err.chain().any(|cause| s3lite_errkit::find::<_, ObjectLocked>(&cause).is_some())
}

// errors.Is stand-in
pub(crate) fn errors_is(err: &Error, target: &dyn std::fmt::Display) -> bool {
    let target_text = target.to_string();
    err.chain().any(|cause| cause.to_string() == target_text)
}

/// Loads the progress of a batch job and checks its submitter. `Ok(false)` when there is nothing to run: the job is
/// complete or refused.
pub async fn batch_load_and_authorize(info: BatchJobInfoRef, ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest, app: &'static AppState) -> Result<bool> {
    if let Err(err) = info.get().load_or_init(ctx, api, job).await {
        return Err(batch_unavailable("loading job progress", Some(err)).unwrap());
    }
    // A completed job is not run again, as replication and key rotation
    // jobs are not: its submitter is not checked again either, so a
    // credential that expired since cannot turn it into a failed job.
    if info.get().complete {
        return Ok(false);
    }
    let (done, err) = info.get().start_authorized(app, ctx, api, job).await;
    if done {
        return err.map_or(Ok(false), Err);
    }
    Ok(true)
}
#[cfg(test)]
#[path = "parse_tag_tests.rs"]
mod parse_tag_tests;
