use crate::cmd::*;
use crate::prelude::*;
use s3lite_xmlio as xml;
use crate::internal::bucket::object::lock as objectlock;
use base64::Engine as _;
use crate::s3_client as s3c;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, Frame, StreamKind, ZipBuf, json_line, pump, stream_reply};
use crate::admin_types;
use crate::pkg::policy;
use crate::internal::bucket::{bandwidth, lifecycle, replication, versioning};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::internal::{event, kms};
use crate::s3_client::pkg::tags;
use std::collections::HashSet;
use std::io::Read;
use bytes::Bytes;
use std::time::Duration;
use crate::domain::kernel::pathx;
use s3lite_kernel::domain::kernel::gojson;
use crate::cmd::admin_bucket_handlers::constants::REPLICATED_IMPORTS;
use crate::cmd::admin_bucket_handlers::imported_config::ImportedConfig;
use crate::cmd::admin_bucket_handlers::import_metadata_fields::ImportMetadataFields;
use crate::cmd::admin_bucket_handlers::step::Step;

/// The query of the request as values (the update operations of a remote target are query keys).
pub fn query_values(call: &AdminCall) -> s3lite_urlkit::Values {
    s3lite_urlkit::parse_query_partial(call.request.uri.query().unwrap_or("")).0
}

/// Overlays the operation `op` of an update of a remote target on the stored target `stored`.
pub fn apply_target_update(stored: &mut admin_types::BucketTarget, update: &admin_types::BucketTarget, op: admin_types::TargetUpdateType, site_replication: bool) {
    match op {
        // credentials are updated in bucket replication only: the site replicator credentials are never shown
        admin_types::CREDENTIALS_UPDATE_TYPE if !site_replication => {
            stored.credentials = update.credentials.clone();
            stored.target_bucket = update.target_bucket.clone();
            stored.secure = update.secure;
            stored.endpoint = update.endpoint.clone();
        }
        admin_types::SYNC_UPDATE_TYPE => stored.replication_sync = update.replication_sync,
        admin_types::PROXY_UPDATE_TYPE => stored.disable_proxy = update.disable_proxy,
        admin_types::PATH_UPDATE_TYPE => stored.path = update.path.clone(),
        admin_types::BANDWIDTH_LIMIT_UPDATE_TYPE => stored.bandwidth_limit = update.bandwidth_limit,
        admin_types::HEALTH_CHECK_DURATION_UPDATE_TYPE => stored.health_check_duration = update.health_check_duration,
        _ => {}
    }
}

/// The result of reading a config of a bucket: None when the bucket has no such config (`absent` knows its not-found error).
pub fn or_absent<T>(read: Result<T>, absent: impl FnOnce(&Error) -> bool) -> Result<Option<T>> {
    match read {
        Ok(config) => Ok(Some(config)),
        Err(err) if absent(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The document of a config that was read: `render` of what was found, None when the bucket has no such config.
pub(super) fn rendered<T>(read: Result<T>, absent: impl FnOnce(&Error) -> bool, render: impl FnOnce(T) -> Result<Vec<u8>>) -> Result<Option<Vec<u8>>> {
    or_absent(read, absent)?.map(render).transpose()
}

/// The document of the versioning of a bucket; a bucket that never had versioning has none to export.
pub(super) fn versioning_document(config: Option<Arc<versioning::Versioning>>) -> Result<Option<Vec<u8>>> {
    let config = config.map(|shared| (*shared).clone()).unwrap_or_default();
    if config.status != versioning::ENABLED && config.status != versioning::SUSPENDED {
        return Ok(None);
    }
    xml::marshal(&config).map(Some)
}

/// Copies the configs the import set from the imported metadata into the stored one, each with its time.
pub(crate) fn apply_imported_bucket_metadata(destination: &mut BucketMetadata, source: &mut BucketMetadata, fields: &ImportMetadataFields) {
    for config in ImportedConfig::ALL.into_iter().filter(|config| fields.has(*config)) {
        let (document, imported_at) = config.slot(source);
        let (document, imported_at) = (std::mem::take(document), *imported_at);
        // The import stamps its fields before creating any missing bucket,
        // and a CORS event stamped before bucket creation is discarded as
        // belonging to an older incarnation, so the imported CORS document takes
        // the same monotonic timestamp a local PutBucketCors would assign.
        let updated_at = if config == ImportedConfig::Cors { local_cors_updated_at(destination, imported_at) } else { imported_at };
        let (stored, stored_at) = config.slot(destination);
        *stored = document;
        *stored_at = updated_at;
    }
}

/// The error of a document that is not well formed XML.
pub(super) fn malformed_xml(cause: impl std::fmt::Display) -> Error {
    anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, cause)
}

/// Stores the document of a config file and the time of the import in the fields of the bucket metadata.
pub(super) fn store_document(metadata: &mut BucketMetadata, config: ImportedConfig, document: Vec<u8>, updated_at: Timestamp) {
    let (stored, stored_at) = config.slot(metadata);
    *stored = document;
    *stored_at = updated_at;
}

/// The document as the replication hooks carry it: base64, None when there is none.
fn encode_document(document: &[u8]) -> Option<String> {
    // TODO(port): Go distinguishes nil from empty slice
    (!document.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(document))
}

/// Stamps the replicated configs that the import changed with the time of the commit and the payload the peers expect.
pub(super) fn stamp_replicated_configs(merged: &mut BucketMetadata, bucket: &str, fields: &ImportMetadataFields, commit_at: Timestamp) {
    for config in REPLICATED_IMPORTS.into_iter().filter(|config| fields.has(*config)) {
        let lock_enabled = !merged.object_lock_config_xml.is_empty();
        let (document, stamp) = config.slot(merged);
        // the document passed the parser of its config when it was read from the archive
        let (payload, _) = bucket_config_payload(bucket, config.file(), document.clone(), lock_enabled).expect("an imported document is a valid config");
        *document = payload;
        *stamp = commit_at;
    }
}

/// The bytes of an entry of the archive, at most `limit`.
fn read_entry(reader: &mut dyn Read, limit: u64) -> Result<Vec<u8>> {
    let mut document = Vec::new();
    reader.take(limit).read_to_end(&mut document).map(|_| document).map_err(Error::from)
}

/// The hook of the bucket metadata the peers get for the configs the import changed, None when there is nothing to tell.
pub(super) fn shared_metadata_hook(bucket: &str, metadata: &BucketMetadata, fields: &ImportMetadataFields, commit_at: Timestamp) -> Option<admin_types::SRBucketMeta> {
    let mut hook = admin_types::SRBucketMeta { bucket: bucket.to_string(), updated_at: commit_at, ..Default::default() };
    let mut needed = false;
    if fields.has(ImportedConfig::Quota) {
        hook.quota = metadata.quota_config_json.clone();
        needed = true;
    }
    if fields.has(ImportedConfig::Policy) {
        hook.policy = metadata.policy_config_json.clone();
        needed |= !hook.policy.is_empty();
    }
    if fields.has(ImportedConfig::Versioning) {
        hook.versioning = encode_document(&metadata.versioning_config_xml);
        needed = true;
    }
    if fields.has(ImportedConfig::Tagging) {
        hook.tags = encode_document(&metadata.tagging_config_xml);
        needed = true;
    }
    if fields.has(ImportedConfig::ObjectLock) {
        hook.object_lock_config = encode_document(&metadata.object_lock_config_xml);
        needed = true;
    }
    if fields.has(ImportedConfig::Sse) {
        hook.sse_config = encode_document(&metadata.encryption_config_xml);
        needed = true;
    }
    needed.then_some(hook)
}

pub(super) fn policy_document(bucket: &str, reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
    // Error out if Content-Length is beyond allowed size.
    if size > MAX_BUCKET_POLICY_SIZE {
        return Err(anyhow!(ERR_POLICY_TOO_LARGE.string()));
    }
    read_entry(reader, size as u64).and_then(|bytes| canonical_policy(bucket, &bytes))
}

/// The canonical document of the bucket policy that `bytes` hold.
fn canonical_policy(bucket: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let bucket_policy = parse_bucket_policy_strict_bytes(bytes, bucket)?;
    // Version in policy must not be empty
    if bucket_policy.version.is_empty() {
        return Err(anyhow!(ERR_POLICY_INVALID_VERSION.string()));
    }
    canonical_bucket_policy(&bucket_policy).map(Option::unwrap_or_default)
}

pub(super) fn tagging_document(reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
    let tags = tags::parse_bucket_xml(reader.take(size as u64)).map_err(malformed_xml)?;
    xml::marshal(&tags)
}

pub(super) fn quota_document(bucket: &str, reader: &mut dyn Read) -> Result<Vec<u8>> {
    read_entry(reader, u64::MAX).and_then(|data| parse_bucket_quota(bucket, &data).map(|_| data))
}

pub(super) fn cors_document(reader: &mut dyn Read, size: i64) -> Result<Vec<u8>> {
    if size > MAX_BUCKET_CORS_SIZE {
        return Err(anyhow!(ERR_ENTITY_TOO_LARGE.string()));
    }
    // Read one byte past the declared size: stopping exactly at sz
    // leaves archive/zip short of EOF, so it never verifies the entry
    // checksum and a corrupt entry carrying well formed XML would be
    // stored as a valid document. The extra byte also lets the reader
    // reject an entry longer than it declares.
    read_entry(reader, (size + 1) as u64).and_then(|document| validate_cors_replication_payload(Some(&document)).map_err(malformed_xml).map(|()| document))
}

/// The encoder of a stream of JSON lines: an item is a line, the idle tick a space.
pub fn json_lines<T: serde::Serialize>(frame: Frame<T>) -> Option<Bytes> {
    match frame {
        Frame::Item(entry) => json_line(&entry).map(Bytes::from),
        Frame::Idle => Some(Bytes::from_static(b" ")),
    }
}

/// A 400 for an invalid argument of the call.
pub(super) fn bad_request(call: &AdminCall, bucket: &str, why: String) -> AdminErr {
    let err = InvalidArgument { bucket: bucket.to_string(), err: Some(anyhow!(why).into()), ..Default::default() };
    call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_BAD_REQUEST, Some(&anyhow::Error::from(err))))
}

/// The replication validation error of an error.
pub(super) fn validation_err(call: &AdminCall, err: &Error) -> AdminErr {
    call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_VALIDATION_ERROR, Some(err)))
}

/// 200 with the JSON of an encoding of a value (in the encoding of the original: `gojson`).
pub(crate) fn json_reply(call: &AdminCall, encoded: serde_json::Result<Vec<u8>>) -> AdminResult {
    match encoded {
        Ok(body) => call.ok_bytes(body),
        Err(err) => Err(call.fail_err(&Error::from(err))),
    }
}

/// The date before which the objects are sent again: that long before now, for `older-than` (a duration), else now.
pub(super) fn reset_before_date(call: &AdminCall, bucket: &str) -> Step<Timestamp> {
    let duration_str = call.form("older-than");
    if duration_str.is_empty() {
        return Ok(utc_now());
    }
    let duration = s3lite_time::parse_signed_duration(&duration_str).map_err(|err| {
        let err = InvalidArgument {
            bucket: bucket.to_string(),
            err: Some(anyhow!("invalid query parameter older-than {} for {} : {}", duration_str, bucket, err).into()),
            ..Default::default()
        };
        call.fail_api(to_api_error(&call.ctx, anyhow::Error::from(err)))
    })?;
    // A duration is at most 292 years, so the date is always one a timestamp holds.
    Ok(Timestamp(utc_now().0 - chrono::Duration::nanoseconds(duration.as_nanos())))
}

/// The ARN of the one remote target the reset applies to.
pub(super) fn resync_target_arn(call: &AdminCall, config: &replication::Config, (bucket, arn): (&str, &str)) -> Step<String> {
    let (has_arn, has_existing_obj_enabled) = config.has_existing_object_replication(arn);
    if !has_arn {
        return Err(call.fail(ERR_REMOTE_TARGET_NOT_FOUND_ERROR));
    }
    if !has_existing_obj_enabled {
        return Err(call.fail(ERR_REPLICATION_NO_EXISTING_OBJECTS));
    }
    let options = replication::ObjectOpts {
        op_type: replication::RESYNC_REPLICATION_TYPE,
        target_arn: arn.to_string(),
        ..Default::default()
    };
    let tgt_arns = config.filter_target_arns(&options);
    if tgt_arns.is_empty() {
        let why = format!("Remote target ARN {arn} missing or ineligible for replication resync");
        return Err(bad_request(call, bucket, why));
    }
    // A named ARN selects the rules of that target only, so several targets are the answer to no ARN.
    if tgt_arns.len() > 1 {
        return Err(bad_request(call, bucket, "ARN should be specified for replication reset".to_string()));
    }
    Ok(tgt_arns[0].clone())
}
