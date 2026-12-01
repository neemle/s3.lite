use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;
use crate::cmd::replication_types::constants::STANDARD_HEADERS;
use crate::cmd::replication_types::case_insensitive_map::CaseInsensitiveMap;
use crate::cmd::replication_types::replica_put_options::ReplicaPutOptions;
use crate::cmd::replication_types::validate_replication_destination_options::ValidateReplicationDestinationOptions;
use s3lite_bucket_types::BucketReplicationSources;

pub async fn put_replication_opts(config: HostPorts<'static>, _ctx: &Ctx, storage_class: &str, obj_info: &ObjectInfo) -> Result<(s3c::PutObjectOptions, bool)> {
    ReplicaPutOptions::new(obj_info)?.build(config, storage_class).await
}

/// isStandardHeader returns true if header is a supported header and not a custom header
pub fn is_standard_header(match_header_key: &str) -> bool {
    equals(match_header_key, &STANDARD_HEADERS)
}

/// gets replication config associated to a given bucket name.
pub async fn get_replication_config(buckets: &BucketsState, ctx: &Ctx, bucket_name: &str) -> Result<Option<replication::Config>> {
    read_replication_config(&*buckets.bucket_metadata_sys, ctx, bucket_name).await
}

async fn read_replication_config(source: &dyn BucketReplicationSources, ctx: &Ctx, bucket_name: &str) -> Result<Option<replication::Config>> {
    match source.get_replication_config(ctx, bucket_name).await {
        Ok((config, _)) => Ok(Some(config.as_ref().clone())),
        Err(error) if s3lite_errkit::has(&error, &BucketReplicationConfigNotFound { bucket: bucket_name.to_owned(), ..Default::default() }) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "replication_config_lookup_tests.rs"]
mod replication_config_lookup_tests;

/// The replication statistics of the process, through their narrow ports; panics when `initBackgroundReplication` has not run yet.
pub fn current_replication_stats(replication: &ReplState) -> Arc<dyn ReplicationStatsHandle> {
    replication.replication_stats.svc_arc().expect("replication stats not initialised")
}

/// Waits a random time of up to a second before the next attempt.
pub(super) async fn retry_pause() {
    let jitter_nanos = rand::RngExt::random_range(&mut rand::rng(), 0..1_000_000_000u64);
    tokio::time::sleep(Duration::from_nanos(jitter_nanos)).await;
}

pub async fn get_crc_meta(config: HostPorts<'static>, oi: &ObjectInfo, part_num: i32, headers: Option<&::http::HeaderMap>) -> (HashMap<String, String>, bool) {
    let mut metadata: HashMap<String, String> = HashMap::new();
    let hdr = headers.cloned().unwrap_or_default();
    let (cs, is_mp) = oi.decrypt_checksums(config, part_num, &hdr).await;
    let cs = cs.unwrap_or_default();
    for (k, value) in cs.iter() {
        if k == xhttp::AMZ_CHECKSUM_TYPE {
            continue;
        }
        let cktype = hash::checksum_string_to_type(k);
        if cktype.is_set() {
            metadata.insert(cktype.key(), value.clone());
            metadata.insert(xhttp::AMZ_CHECKSUM_ALGO.to_string(), cktype.string());
            // Without the type the target creates a COMPOSITE multipart
            // upload and rejects the full object CRC on completion.
            if is_mp && cktype.can_merge() && cs.get(xhttp::AMZ_CHECKSUM_TYPE).map(std::string::String::as_str) == Some(xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT) {
                metadata.insert(xhttp::AMZ_CHECKSUM_TYPE.to_string(), xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT.to_string());
            }
        }
    }
    (metadata, is_mp)
}

// clone of an error value (anyhow::Error is not Clone)
pub fn clone_err<E: std::fmt::Display>(err: &Option<E>) -> Option<Error> {
    err.as_ref().map(|err| anyhow!("{err}"))
}

/// replicationTaggingTimestamp carries a recorded removal even when tags are
/// empty. Only legacy nonempty tags use ModTime; absence is not a tombstone.
pub fn replication_tagging_timestamp(obj_info: &ObjectInfo) -> Result<Timestamp> {
    let (stamp, ok) = CaseInsensitiveMap(&obj_info.user_defined).lookup(&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}"));
    if ok {
        return parse_rfc3339_nano(&stamp);
    }
    if !obj_info.user_tags.is_empty() {
        return Ok(obj_info.mod_time);
    }
    Ok(Timestamp::default())
}

/// validateReplicationDestination returns error if replication destination bucket missing or not configured
/// It also returns true if replication destination is same as this server.
pub async fn validate_replication_destination(app: &'static AppState, ctx: &Ctx, bucket: &str, r_cfg: &replication::Config, options: Option<&ValidateReplicationDestinationOptions>) -> (bool, APIError) {
    app.repl.bucket_target_sys.validate_replication_destination(ctx, bucket, r_cfg, options).await
}
