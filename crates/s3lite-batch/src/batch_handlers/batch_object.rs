use crate::chain::continue_with;
use crate::prelude::Result;
use crate::{
    BATCH_EXPIRE_FORMAT, BATCH_EXPIRE_NAME, BATCH_EXPIRE_VERSION_V1,
    BATCH_KEY_ROTATE_VERSION_V1, BATCH_KEY_ROTATION_FORMAT, BATCH_KEY_ROTATION_NAME,
    BatchAuthzRequest, BatchJobInfo, BatchJobPrincipal, BucketsState, CaseInsensitiveMap,
    ObjectInfo, ReplState, batch_log_if,
};
use bytes::Bytes;
use std::time::Duration;
use std::collections::HashMap;
use anyhow::anyhow;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::s3_client as s3c;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::s3_client::pkg::tags;
use crate::internal::amztime;
use crate::pkg::policy;
use crate::batch_handlers::constants::{BATCH_JOB_PREFIX, BATCH_REPL_FORMAT, BATCH_REPL_NAME, BATCH_REPL_VERSION_V1, REDACTED_TEXT};
use crate::batch_handlers::batch_job_request::BatchJobRequest;
use crate::batch_handlers::copied_lock::CopiedLock;
use crate::batch_handlers::pull_write::PullWrite;

// time.Since(t) as a std Duration (negative clamps to zero)
pub fn batch_time_since(time: Timestamp) -> Duration {
    (Timestamp::now() - time).to_std().unwrap_or_default()
}

pub(super) fn redact(secret: &mut String) {
    if !secret.is_empty() {
        *secret = REDACTED_TEXT.to_string();
    }
}

pub async fn notify_endpoint(replication: &ReplState, ctx: &Ctx, info: &BatchJobInfo, endpoint: &str, token: &str) -> Result<()> {
    if endpoint.is_empty() {
        return Ok(());
    }

    let buffer = batch_job_info_json(info);

    let ctx = ctx.with_timeout(Duration::from_secs(10));

    let res: Result<()> = async {
        let mut request = ::http::Request::post(endpoint).header("Content-Type", "application/json");
        if !token.is_empty() {
            request = request.header("Authorization", token);
        }

        let transport = replication.instance_transport().unwrap_or_else(|| xhttp::DEFAULT_TRANSPORT.clone());
        let response = xhttp::round_trip_ctx(&*transport, &ctx, request.body(Bytes::from(buffer))?).await?;

        if response.status() != ::http::StatusCode::OK {
            return Err(anyhow!("{}", response.status()));
        }

        Ok(())
    }
    .await;
    ctx.cancel();
    res
}

// The Object Lock headers among the metadata, taken out of it.
fn take_object_lock_headers(metadata: &mut HashMap<String, String>) -> ::http::HeaderMap {
    let mut headers = ::http::HeaderMap::new();
    let names = [xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD];
    metadata.retain(|key, value| match names.iter().find(|name| key.to_lowercase() == name.to_lowercase()) {
        Some(name) => {
            xhttp::hdr::set(&mut headers, name, value);
            false
        }
        None => true,
    });
    headers
}

// batchPullObjectLock prepares the Object Lock metadata that a pull writes
// with a version, as a PUT would on the destination: Object Lock metadata
// copied from the source must be valid, a version without retention takes the
// destination bucket's default retention, and both are dated with the
// destination's clock. Outside a lock-enabled bucket the metadata has no
// meaning and is not written. It reports the retention and legal hold that
// the pull copies from the source.
pub async fn batch_pull_object_lock(buckets: &BucketsState, bucket: &str, metadata: &mut HashMap<String, String>) -> Result<CopiedLock> {
    let config = buckets.bucket_object_lock_sys.get_value(bucket).await;
    // (A bucket whose lock configuration cannot be read is refused by the call that reads it.)
    continue_with(config, |config| async move { pull_object_lock_of(config, metadata) }).await
}

fn pull_object_lock_of(config: objectlock::Retention, metadata: &mut HashMap<String, String>) -> Result<CopiedLock> {
    let headers = take_object_lock_headers(metadata);
    let mut copied = CopiedLock::default();
    if !config.lock_enabled {
        return Ok(copied);
    }
    let mode_key = xhttp::AMZ_OBJECT_LOCK_MODE.to_lowercase();
    let until_key = xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_lowercase();
    // (The default retention is dated with the clock that dated it in the configuration: it fails only when the clock does.)
    let retention: Result<()> = if !xhttp::hdr::get(&headers, xhttp::AMZ_OBJECT_LOCK_MODE).is_empty() || !xhttp::hdr::get(&headers, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE).is_empty() {
        // A copied retention may have expired already.
        objectlock::parse_object_lock_retention_headers(&headers, true).map(|(mode, until)| {
            metadata.insert(mode_key, mode.to_string());
            metadata.insert(until_key, amztime::iso8601_format(until.time.unwrap_or_default()));
            copied.retention = true;
        })
    } else if config.validity > chrono::Duration::zero() {
        objectlock::utc_now_ntp().map(|now| {
            metadata.insert(mode_key, config.mode.to_string());
            metadata.insert(until_key, amztime::iso8601_format(now + config.validity));
        })
    } else {
        Ok(())
    };
    retention
        .and_then(|()| {
            if !headers.contains_key(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD) {
                return Ok(());
            }
            objectlock::parse_object_lock_legal_hold_headers(&headers).map(|hold| {
                metadata.insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase(), hold.status.to_string());
                copied.legal_hold = true;
            })
        })
        .map(|()| copied)
}

// The name of a request value for the header it carries: "x-amz-object-lock-mode" is "object-lock-mode".
fn condition_key(header: &str) -> String {
    header.to_lowercase().trim_start_matches("x-amz-").to_string()
}

fn add_lock_values(values: &mut HashMap<String, Vec<String>>, metadata: &CaseInsensitiveMap<'_>, copied: CopiedLock) {
    let mut headers = Vec::new();
    if copied.retention {
        headers.extend([xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE]);
    }
    if copied.legal_hold {
        headers.push(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD);
    }
    for header in headers {
        values.insert(condition_key(header), vec![metadata.lookup(header).0]);
    }
}

fn add_tag_values(values: &mut HashMap<String, Vec<String>>, tag_text: &str) {
    let Ok(parsed) = tags::parse_object_tags(tag_text) else {
        return;
    };
    let tag_map = parsed.to_map();
    for (key, value) in &tag_map {
        values.insert(path_join(&["RequestObjectTag", key]), vec![value.clone()]);
    }
    values.insert("RequestObjectTagKeys".to_string(), tag_map.keys().cloned().collect());
}

// pullAuthzRequests are the writes of one version that a pull makes to the
// destination key: the version, with the tags, retention and legal hold it
// copies, and the replication permission for a version ID it keeps.
//
// The pull does not encrypt what it writes, so it supplies no encryption
// values, whatever the source reports; and it does not read the destination
// version it may replace, so the tags of that version are unknown.
pub fn pull_authz_requests(write: &PullWrite<'_>) -> Vec<BatchAuthzRequest> {
    let metadata = CaseInsensitiveMap(write.user_defined);
    let (tag_text, has_tag_header) = metadata.lookup(xhttp::AMZ_OBJECT_TAGGING);
    let has_tags = has_tag_header && !tag_text.is_empty();
    let mut values: HashMap<String, Vec<String>> = HashMap::new();
    add_lock_values(&mut values, &metadata, write.copied_lock);
    if has_tags {
        add_tag_values(&mut values, &tag_text);
    }
    let mut actions: Vec<policy::Action> = vec![policy::PUT_OBJECT_ACTION];
    actions.extend(write.keeps_version.then_some(policy::REPLICATE_OBJECT_ACTION));
    actions.extend(has_tags.then_some(policy::PUT_OBJECT_TAGGING_ACTION));
    actions.extend(write.copied_lock.retention.then_some(policy::PUT_OBJECT_RETENTION_ACTION));
    actions.extend(write.copied_lock.legal_hold.then_some(policy::PUT_OBJECT_LEGAL_HOLD_ACTION));
    let template = BatchAuthzRequest { bucket: write.bucket.to_string(), object: write.object.to_string(), version_id: write.version_id.to_string(), tags_unknown: true, values, ..Default::default() };
    actions.into_iter().map(|action| BatchAuthzRequest { action, ..template.clone() }).collect()
}

// Authorizes each request of a batch job for its principal, stopping at the first denial.
pub(crate) async fn authorize_all(principal: &BatchJobPrincipal, requests: impl IntoIterator<Item = BatchAuthzRequest>) -> Result<()> {
    for request in requests {
        principal.authorize(request).await?;
    }
    Ok(())
}

// The number of parts of a multipart upload that an ETag like "<hash>-<parts>" names.
pub(super) fn multipart_part_count(e_tag: &str) -> Result<Option<i64>> {
    let pieces: Vec<&str> = e_tag.split('-').collect();
    match pieces[..] {
        [_, parts_count] => Ok(Some(parts_count.parse::<i64>()?)),
        _ => Ok(None),
    }
}

// toObjectInfo converts s3c.ObjectInfo to ObjectInfo
pub fn to_object_info(bucket: &str, object: &str, client_info: s3c::ObjectInfo) -> ObjectInfo {
    let tags = tags::map_to_object_tags(&client_info.user_tags).unwrap_or_default();
    let mut user_defined: HashMap<String, String> = client_info.metadata.iter().map(|(key, values)| (key.clone(), values[0].clone())).collect();
    let content_encoding = user_defined.get(xhttp::CONTENT_ENCODING).or_else(|| user_defined.get(&xhttp::CONTENT_ENCODING.to_lowercase())).cloned();
    user_defined.entry(xhttp::AMZ_STORAGE_CLASS.to_string()).or_insert_with(|| client_info.storage_class.clone());
    user_defined.extend(client_info.user_metadata.iter().map(|(key, value)| (key.clone(), value.clone())));
    ObjectInfo {
        bucket: bucket.to_string(),
        name: object.to_string(),
        mod_time: client_info.last_modified,
        size: client_info.size,
        e_tag: client_info.e_tag.clone(),
        version_id: client_info.version_id.clone(),
        is_latest: client_info.is_latest,
        delete_marker: client_info.is_delete_marker,
        content_type: client_info.content_type.clone(),
        expires: client_info.expires,
        storage_class: client_info.storage_class.clone(),
        replication_status_internal: client_info.replication_status.clone(),
        user_tags: tags.string(),
        content_encoding: content_encoding.unwrap_or_default(),
        user_defined,
        ..Default::default()
    }
}

// json.Marshal(ri): the json:"-" fields are left out.
pub fn batch_job_info_json(info: &BatchJobInfo) -> Vec<u8> {
    let mut json = serde_json::to_value(info).unwrap_or_default();
    json.as_object_mut().into_iter().for_each(|fields| {
        fields.remove("Version");
        fields.remove("Bucket");
        fields.remove("Object");
    });
    serde_json::to_vec(&json).unwrap_or_default()
}

// time.Second (ns)

pub fn get_job_path(job: &BatchJobRequest) -> String {
    path_join(&[BATCH_JOB_PREFIX, &job.id])
}

// The result of a fallible step, logged when it failed.
pub(super) fn logged<T>(ctx: &Ctx, result: Result<T>) -> Result<T> {
    if let Err(error) = &result {
        batch_log_if(ctx, Some(error), &[]);
    }
    result
}

// The version a new job of this kind starts its progress with.
// (A job of no kind has no report to look for: its report path is an error before the progress is read.)
pub(super) fn first_progress_version(job: &BatchJobRequest) -> i64 {
    if job.replicate.is_some() {
        BATCH_REPL_VERSION_V1 as i64
    } else if job.key_rotate.is_some() {
        BATCH_KEY_ROTATE_VERSION_V1 as i64
    } else {
        BATCH_EXPIRE_VERSION_V1 as i64
    }
}

// The format and version of the report file of a job kind, from the file name.
pub(super) fn report_header_of(path: &str) -> Result<(u16, u16)> {
    let base = std::path::Path::new(path).file_name().map_or_default(|name| name.to_string_lossy().to_string());
    if base == BATCH_REPL_NAME {
        Ok((BATCH_REPL_FORMAT, BATCH_REPL_VERSION_V1))
    } else if base == BATCH_KEY_ROTATION_NAME {
        Ok((BATCH_KEY_ROTATION_FORMAT as u16, BATCH_KEY_ROTATE_VERSION_V1 as u16))
    } else if base == BATCH_EXPIRE_NAME {
        Ok((BATCH_EXPIRE_FORMAT as u16, BATCH_EXPIRE_VERSION_V1 as u16))
    } else {
        Err(anyhow!("no supported batch job request specified"))
    }
}
#[cfg(test)]
#[path = "batch_object_tests.rs"]
mod batch_object_tests;
