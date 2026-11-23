//! The replication calls of a bucket that are not part of the S3 protocol: the reset of the replication of existing
//! objects, its status, the replication metrics and the check of the replication credentials, under
//! `/api/v1/buckets/{bucket}/replication/{reset,reset-status,metrics,check}`. They authorize the S3 action the old S3
//! subresource handlers asked for, on the bucket.
use super::super::rest_kit::{AdminCall, AdminErr, AdminResult};
use anyhow::anyhow;
use crate::cmd::bucket;
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_config::internal::config;
use s3lite_crypto::internal::crypto::Type;
use s3lite_kernel::domain::kernel::arn;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AuthPorts, BucketConfigRules, BucketEncryptionQueries, BucketMetadataStore,
    BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries,
    BucketReplicationResyncStatus, BucketReplicationSources, BucketVersioningQueries,
    ClusterUsageReports, ErrorCodeMapExt, HostPorts, LifecycleSysHandle, NO_ERROR, ObjectIO,
    PoolDecommissionControl, RemoteTargetAdministration, RemoteTargetCatalog, ReplicationResync,
    ReplicationSlots, ReplicationStatsReports, ResyncOpts, ResyncTarget, ResyncTargetsInfo,
    SiteResyncControl, SrDepsPorts, TargetClient, TargetReplicationResyncStatus,
    ValidateReplicationDestinationOptions, current_replication_stats, load_bucket_resync_metadata,
    object_err_view, rt, target, to_api_error, validate_replication_destination,
};
use s3lite_types::cmd::{HTTPRangeSpecMethods, RemoteTargetConnectionErr, is_replication_permission_check};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_BAD_REQUEST, ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE,
    ERR_REMOTE_TARGET_NOT_FOUND_ERROR, ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR,
    ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR, ERR_REPLICATION_NEEDS_VERSIONING_ERROR,
    ERR_REPLICATION_NO_EXISTING_OBJECTS, ERR_REPLICATION_REMOTE_CONNECTION_ERROR,
    ERR_REPLICATION_VALIDATION_ERROR,
};
use s3lite_types::reloc::misc::must_get_uuid;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::domain::kernel::pathx;
use crate::internal::bucket::bandwidth;
use crate::internal::bucket::replication;
use crate::pkg::policy;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use crate::s3_client as s3c;
use s3lite_kernel::domain::kernel::gojson;
use s3lite_time::Timestamp;

type Step<T> = std::result::Result<T, AdminErr>;

/// The reset of the replication to one remote target.
struct ResetPlan {
    bucket: String,
    arn: String,
    tgt_arn: String,
    reset_id: String,
    before: Timestamp,
}

/// A 400 for an invalid argument of the call.
fn bad_request(call: &AdminCall, bucket: &str, why: String) -> AdminErr {
    let err = InvalidArgument { bucket: bucket.to_string(), err: Some(anyhow!(why).into()), ..Default::default() };
    call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_BAD_REQUEST, Some(&anyhow::Error::from(err))))
}

/// The replication validation error of an error.
fn validation_err(call: &AdminCall, err: &Error) -> AdminErr {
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
fn reset_before_date(call: &AdminCall, bucket: &str) -> Step<Timestamp> {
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
fn resync_target_arn(call: &AdminCall, config: &replication::Config, (bucket, arn): (&str, &str)) -> Step<String> {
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

/// The per-target status document of a resync status.
fn resync_info(brs: &BucketReplicationResyncStatus, arn: &str) -> ResyncTargetsInfo {
    let target = |(tarn, state): (&String, &TargetReplicationResyncStatus)| ResyncTarget {
        arn: tarn.clone(),
        reset_id: state.resync_id.clone(),
        start_time: state.start_time,
        end_time: state.last_update,
        resync_status: state.resync_status.string(),
        replicated_size: state.replicated_size,
        replicated_count: state.replicated_count,
        failed_size: state.failed_size,
        failed_count: state.failed_count,
        bucket: state.bucket.clone(),
        object: state.object.clone(),
        ..Default::default()
    };
    let wanted = brs.targets_map.iter().filter(|(tarn, _)| arn.is_empty() || *tarn == arn);
    ResyncTargetsInfo { targets: wanted.map(target).collect() }
}

/// The object the credentials check writes and removes on the target.
pub(crate) fn replication_validation_object(rt: HostPorts<'static>, rule: &replication::Rule) -> String {
    pathx::join(&[rule.prefix().as_str(), SYS_RESERVED_BUCKET, rt.node.local_node_name_hex().as_str(), "deleteme"])
}

/// The options of the probe upload: a replica of a made-up version, flagged as a validity check.
fn probe_put_options() -> s3c::PutObjectOptions {
    s3c::PutObjectOptions {
        internal: s3c::AdvancedPutOptions {
            source_version_id: must_get_uuid(),
            replication_status: s3c::REPLICATION_STATUS_REPLICA,
            source_m_time: Timestamp::now(),
            replication_request: true, // tells a replication request from a mirroring client's
            replication_validity_check: true, // set this to validate the replication config
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The options of the probe delete (of the delete marker or of the version), flagged as a validity check.
fn probe_remove_options(version_id: String, delete_marker: bool) -> s3c::RemoveObjectOptions {
    s3c::RemoveObjectOptions {
        version_id: version_id,
        internal: s3c::AdvancedRemoveOptions {
            replication_delete_marker: delete_marker,
            replication_m_time: Timestamp::now(),
            replication_status: s3c::REPLICATION_STATUS_REPLICA,
            replication_request: true, // tells a replication request from a mirroring client's
            replication_validity_check: true, // set this to validate the replication config
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The error of a probe call fails the check unless it is the permission check of the replication.
fn probe_failure(call: &AdminCall, (bucket, object): (&str, &str), err: &Error, what: &str) -> Step<()> {
    if is_replication_permission_check(&object_err_view(err, &[bucket, object])) {
        return Ok(());
    }
    Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_VALIDATION_ERROR, Some(&anyhow!("{what}: {err}")))))
}

/// The target of the rule must be object lock enabled when the source is: a bucket that has an object lock configuration has it
/// enabled, so the target answers with an error when it has none.
async fn check_target_lock(call: &AdminCall, clnt: &TargetClient) -> Step<()> {
    clnt.get_object_lock_config(&call.ctx, &clnt.bucket).await.map(|_| ()).map_err(|error| validation_err(call, &error))
}

/// The target of the rule must be versioned.
async fn check_target_versioning(call: &AdminCall, clnt: &TargetClient) -> Step<()> {
    let vcfg = clnt.get_bucket_versioning(&call.ctx, &clnt.bucket).await.map_err(|error| validation_err(call, &error))?;
    if !vcfg.enabled() {
        let why = anyhow!("target bucket {} is not versioned", clnt.bucket);
        return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR, Some(&why))));
    }
    Ok(())
}

/// Fakes a PutObject and the removals on the target of the rule to validate the permissions of the replication user.
async fn probe_permissions(call: &AdminCall, bucket: &str, clnt: &TargetClient, object: &str) -> Step<()> {
    let buffer: Vec<u8> = b"a".repeat(8);
    let core = s3c::Core { client: clnt.client.clone() };
    let reader = std::io::Cursor::new(buffer.clone());
    let size = buffer.len() as i64;
    let ui = match core.put_object(&call.ctx, s3lite_s3client::ObjectUpload::new(&clnt.bucket, object, reader, size), s3lite_s3client::PayloadChecksums::new("", ""), probe_put_options()).await {
        Ok(ui) => ui,
        Err(error) => {
            probe_failure(call, (bucket, object), &error, "s3:ReplicateObject permissions missing for replication user")?;
            s3c::UploadInfo::default()
        }
    };
    let removed = core.remove_object(&call.ctx, &clnt.bucket, object, probe_remove_options(ui.version_id.clone(), true)).await;
    if let Err(error) = removed {
        probe_failure(call, (bucket, object), &error, "s3:ReplicateDelete permissions missing for replication user")?;
    }
    // fake a versioned delete - to ensure deny policies are not in place
    let removed = core.remove_object(&call.ctx, &clnt.bucket, object, probe_remove_options(ui.version_id, false)).await;
    if let Err(error) = removed {
        let what = "s3:ReplicateDelete/s3:DeleteObject permissions missing for replication user";
        probe_failure(call, (bucket, object), &error, what)?;
    }
    Ok(())
}

impl AdminAPIHandlers {
    /// The replication config of the bucket (the error of the S3 API when there is none).
    async fn bucket_replication_config(&self, call: &AdminCall, bucket: &str) -> Step<Arc<replication::Config>> {
        let found = self.app.buckets.bucket_metadata_sys.get_replication_config(&call.ctx, bucket).await;
        found.map(|(config, _)| config).map_err(|error| call.fail_s3(&error))
    }

    // ResetBucketReplicationStartHandler - PUT /api/v1/buckets/{bucket}/replication/reset?arn=&older-than=&reset-id=:
    // starts a replication reset for all objects in a bucket which qualify for replication and re-syncs the object(s)
    // to the target, provided ExistingObjectReplication is enabled for the qualifying rule. It is meant for situations
    // where the remote target is entirely lost and previously replicated objects need to be re-synced. If a resync is
    // already in progress it answers an error.
    pub(crate) async fn reset_bucket_replication_start_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let object_api = call.auth_bucket(policy::RESET_BUCKET_REPLICATION_STATE_ACTION, &bucket).await?;
        let before = reset_before_date(&call, &bucket)?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let config = self.bucket_replication_config(&call, &bucket).await?;
        let arn = call.form("arn");
        let tgt_arn = resync_target_arn(&call, &config, (&bucket, &arn))?;
        let reset_id = Some(call.form("reset-id")).filter(|id| !id.is_empty()).unwrap_or_else(must_get_uuid);
        let plan = ResetPlan { bucket, arn, tgt_arn, reset_id, before };
        self.update_reset_target(&call, &plan).await?;
        self.start_resync(&call, object_api, &plan).await?;
        let target = ResyncTarget { arn: plan.tgt_arn, reset_id: plan.reset_id, ..Default::default() };
        json_reply(&call, gojson::to_vec(&ResyncTargetsInfo { targets: vec![target] }))
    }

    /// Marks the remote target with the reset and saves the targets of the bucket.
    async fn update_reset_target(&self, call: &AdminCall, plan: &ResetPlan) -> Step<()> {
        let replication = &self.app.repl;
        let mut target = replication.bucket_target_sys.get_remote_bucket_target_by_arn(&call.ctx, &plan.bucket, &plan.tgt_arn);
        target.reset_before_date = plan.before;
        target.reset_id = plan.reset_id.clone();
        if let Err(error) = replication.bucket_target_sys.set_target(&call.ctx, &plan.bucket, &target, true).await {
            let api_err = if s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&error).is_some() {
                ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_REMOTE_CONNECTION_ERROR, Some(&error))
            } else {
                to_api_error(&call.ctx, error)
            };
            return Err(call.fail_api(api_err));
        }
        self.save_bucket_targets(call, &plan.bucket).await
    }

    /// Starts the resync of the bucket to the target.
    async fn start_resync(&self, call: &AdminCall, object_api: Arc<dyn ObjectLayer>, plan: &ResetPlan) -> Step<()> {
        let pool = self.app.repl.pool().await.expect("the replication pool is set once by the boot, with a value");
        let options = ResyncOpts {
            bucket: plan.bucket.clone(),
            arn: plan.arn.clone(),
            resync_id: plan.reset_id.clone(),
            resync_before: plan.before,
        };
        pool.start_resync(&call.ctx, object_api, options).await.map_err(|error| bad_request(call, &plan.bucket, error.to_string()))
    }

    // ResetBucketReplicationStatusHandler - GET /api/v1/buckets/{bucket}/replication/reset-status?arn=: the status of
    // the replication reset of the bucket, for the remote target `arn` (all of them without it).
    pub(crate) async fn reset_bucket_replication_status_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let arn = call.form("arn");
        let object_api = call.auth_bucket(policy::RESET_BUCKET_REPLICATION_STATE_ACTION, &bucket).await?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        self.bucket_replication_config(&call, &bucket).await?;
        let brs = load_bucket_resync_metadata(&call.ctx, &bucket, object_api).await.map_err(|error| {
            bad_request(&call, &bucket, format!("replication resync status not available for {arn} ({error})"))
        })?;
        json_reply(&call, gojson::to_vec(&resync_info(&brs, &arn)))
    }

    // GetBucketReplicationMetricsHandler - GET /api/v1/buckets/{bucket}/replication/metrics: the replication metrics of
    // the bucket.
    pub(crate) async fn get_bucket_replication_metrics_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let object_api = call.auth_bucket(policy::GET_REPLICATION_CONFIGURATION_ACTION, &bucket).await?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        self.bucket_replication_config(&call, &bucket).await?;
        let mut stats = current_replication_stats(&self.app.repl).get_latest_replication_stats(&bucket).await;
        let bw_rpt = self.app.notify.notification_sys.get_bandwidth_reports(&call.ctx, &[bucket.clone()]).await;
        for (arn, state) in stats.replication_stats.stats.iter_mut() {
            let options = bandwidth::BucketOptions { name: bucket.clone(), replication_arn: arn.clone() };
            if let Some(bw) = bw_rpt.bucket_stats.get(&options) {
                state.band_width_limit_in_bytes_per_second = bw.limit_in_bytes_per_second;
                state.current_bandwidth_in_bytes_per_second = bw.current_bandwidth_in_bytes_per_second;
            }
        }
        let boot = chrono::DateTime::<chrono::Utc>::from(*self.app.life.boot_time);
        stats.uptime = utc_now().timestamp() - boot.timestamp();
        json_reply(&call, gojson::to_vec(&stats))
    }

    // ValidateBucketReplicationCredsHandler - GET /api/v1/buckets/{bucket}/replication/check: validates the replication
    // credentials of the rules of the bucket against their targets.
    pub(crate) async fn validate_bucket_replication_creds_handler(&self, call: AdminCall) -> AdminResult {
        let bucket = call.form("bucket");
        let object_api = call.auth_bucket(policy::GET_REPLICATION_CONFIGURATION_ACTION, &bucket).await?;
        let info = object_api.get_bucket_info(&call.ctx, &bucket, BucketOptions::default()).await;
        info.map_err(|error| validation_err(&call, &error))?;
        if !self.app.buckets.bucket_versioning_sys.enabled(&bucket).await {
            return Err(call.fail(ERR_REPLICATION_NEEDS_VERSIONING_ERROR));
        }
        let found = self.app.buckets.bucket_metadata_sys.get_replication_config(&call.ctx, &bucket).await;
        let (config, _) = found.map_err(|error| {
            call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR, Some(&error)))
        })?;
        let lock_enabled = self.app.buckets.bucket_object_lock_sys.get_value(&bucket).await.is_ok_and(|retention| retention.lock_enabled);
        let same_target = self.checked_destination(&call, &bucket, &config).await?;
        config.ensure_valid(&bucket, same_target).map_err(|error| validation_err(&call, &error))?;
        for rule in config.rules.iter().filter(|rule| rule.status != replication::DISABLED) {
            self.check_rule_target(&call, &bucket, rule, (same_target, lock_enabled)).await?;
        }
        call.ok()
    }

    /// Validates the destination of the replication config (with the remote bucket): whether it is the same server.
    async fn checked_destination(&self, call: &AdminCall, bucket: &str, config: &replication::Config) -> Step<bool> {
        let options = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };
        let (same_target, api_err) = validate_replication_destination(self.app, &call.ctx, bucket, config, Some(&options)).await;
        if api_err != *NO_ERROR {
            return Err(call.fail_api(api_err));
        }
        Ok(same_target)
    }

    /// Checks the target of one rule: lock, versioning and the permissions of the replication user.
    async fn check_rule_target(
        &self,
        call: &AdminCall,
        bucket: &str,
        rule: &replication::Rule,
        flags: (bool, bool), // the target is the same server, the source has object lock
    ) -> Step<()> {
        let (same_target, lock_enabled) = flags;
        let Some(clnt) = self.app.repl.bucket_target_sys.get_remote_target_client(bucket, &rule.destination.bucket) else {
            let why = anyhow!("replication config with rule ID {} has a stale target", rule.id);
            return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REMOTE_TARGET_NOT_FOUND_ERROR, Some(&why))));
        };
        if lock_enabled {
            check_target_lock(call, &clnt).await?;
        }
        check_target_versioning(call, &clnt).await?;
        if same_target && bucket == clnt.bucket {
            return Err(call.fail(ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE));
        }
        probe_permissions(call, bucket, &clnt, &replication_validation_object(self.app.host_ports(), rule)).await
    }
}
