use base64::Engine;
use crate::prelude::{Error, Result};
use crate::{
    BatchJobKV, BatchRotatePools, ObjRef, ObjectInfo, ObjectLayer, ObjectOptions,
    RESERVED_METADATA_PREFIX, RequestError, batch_unavailable,
};
use std::collections::HashMap;
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::internal::{crypto, kms};
use crate::batch_rotate::constants::ERR_BATCH_ROTATE_MOVING;

// batchKeyRotateContext decodes the persisted configuration on every run. It
// must not depend on unpersisted derived state or mutate shared job options.
pub fn batch_key_rotate_context(encoded: &str) -> Result<kms::Context> {
    if encoded.is_empty() {
        return Ok(kms::Context::default());
    }
    let decoded = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    // Saving the context replaces invalid UTF-8 and can collapse distinct
    // keys, changing the associated data required to decrypt the object.
    if std::str::from_utf8(&decoded).is_err() {
        return Err(Error::from(RequestError::InvalidArgument).context("KMS context must be valid UTF-8"));
    }
    // jsoniter.ConfigCompatibleWithStandardLibrary.Unmarshal(decoded, &ctx)
    let entries: Option<HashMap<String, String>> = serde_json::from_slice(&decoded)?;
    // if ctx == nil { ctx = kms.Context{} }
    Ok(kms::Context(entries.unwrap_or_default()))
}

/// Whether one of the `filters` matches one of the key/value `pairs`.
pub(super) fn any_pair_matches<'a>(filters: &[BatchJobKV], pairs: impl Iterator<Item = (&'a String, &'a String)> + Clone) -> bool {
    filters.iter().any(|filter| pairs.clone().any(|(key, value)| filter.match_(&BatchJobKV { key: key.clone(), value: value.clone(), ..Default::default() })))
}

// time.Since(time) in nanoseconds
pub(super) fn since_ns(time: Timestamp) -> i64 {
    (Timestamp::now() - time).num_nanoseconds().unwrap_or(i64::MAX)
}

// time.Time.IsZero()
pub(super) fn is_unset(time: &Timestamp) -> bool {
    time.timestamp() == 0 || chrono::Datelike::year(&**time) == 1
}

// batchAuthoritativeVersion returns the version obj as all its copies
// describe it. With several pools a version can have copies in more than one
// pool, and a read returns one of them; the merged copy carries the newest
// Object Lock and tag state. The caller holds the object's write lock.
pub async fn batch_authoritative_version(pools: Option<&dyn BatchRotatePools>, ctx: &Ctx, bucket: &str, object: &str, version: ObjectInfo) -> Result<ObjectInfo> {
    match pools {
        Some(pools) => pools.batch_authoritative_version(ctx, bucket, object, version).await,
        None => Ok(version),
    }
}

// batchAuthoritativeRead is batchAuthoritativeVersion for a version that has
// been opened for reading. It takes the object's read lock itself, since an
// opened reader may hold none.
pub(crate) async fn batch_authoritative_read(pools: Option<&dyn BatchRotatePools>, ctx: &Ctx, at: ObjRef<'_>, version: ObjectInfo) -> Result<ObjectInfo> {
    let ObjRef { bucket, object } = at;
    match pools {
        Some(pools) => pools.batch_authoritative_read(ctx, bucket, object, version).await,
        None => Ok(version),
    }
}

/// Drops the encryption, compression and size entries of `user_defined`, and takes `sealed` in their place.
pub(super) fn replace_encryption_metadata(user_defined: &mut HashMap<String, String>, sealed: HashMap<String, String>) {
    crypto::remove_internal_entries(user_defined);
    for stale in [crypto::META_CONTEXT.to_string(), format!("{RESERVED_METADATA_PREFIX}compression"), format!("{RESERVED_METADATA_PREFIX}actual-size")] {
        user_defined.remove(&stale);
    }
    user_defined.extend(sealed);
}

/// The rewrite replaces the stored metadata with UserDefined, which a read returns without the tags and the expiry: keep
/// them.
pub fn keep_tags_and_expiry(object: &mut ObjectInfo) {
    if !object.user_tags.is_empty() {
        object.user_defined.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), object.user_tags.clone());
    }
    if !object.expires.is_zero() {
        object.user_defined.insert("expires".to_string(), object.expires_str());
    }
}

// batchRotateRead reads the version that a rotation rewrites, as GetObjectInfo does. With several pools it also returns the
// pool of the copy it read, otherwise -1. The caller holds the object lock.
//
// A copy in a pool that a decommission or a rebalance is moving is the source of that move, which must not change under it,
// and rewriting a copy in another pool would change which copy the version's metadata comes from. Such a version is left to
// a later run (errBatchRotateMoving).
pub async fn batch_rotate_read(pools: Option<&dyn BatchRotatePools>, ctx: &Ctx, api: &dyn ObjectLayer, bucket: &str, object: &str, options: ObjectOptions) -> Result<(ObjectInfo, i64)> {
    if let Some(pools) = pools
        && let Some(read) = pools.batch_rotate_read(ctx, bucket, object, options.clone()).await?
    {
        if pools.pool_is_moving(read.1 as usize) {
            return Err(ERR_BATCH_ROTATE_MOVING.clone().into());
        }
        return Ok(read);
    }
    let info = api.get_object_info(ctx, bucket, object, options).await?;
    Ok((info, -1))
}

/// A rotation that waits for the move of its version to end is a job that is unavailable for now.
pub(super) fn moving_as_unavailable(error: Error) -> Error {
    if !s3lite_errkit::has(&error, &ERR_BATCH_ROTATE_MOVING) {
        return error;
    }
    batch_unavailable("object is being moved", Some(error)).expect("an unavailable error is built from the error given")
}

#[cfg(test)]
#[path = "batch_rotate_tests.rs"]
mod batch_rotate_tests;
