//! The replication calls of a bucket that are not part of the S3 protocol: the reset of the replication of existing
//! objects, its status, the replication metrics and the check of the replication credentials, under
//! `/api/v1/buckets/{bucket}/replication/{reset,reset-status,metrics,check}`. They authorize the S3 action the old S3
//! subresource handlers asked for, on the bucket.
use super::super::rest_kit::{AdminCall, AdminErr, AdminResult};
use super::super::*;
use crate::domain::kernel::pathx;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::replication;
use crate::pkg::policy;
use crate::prelude::*;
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

/// The error of a bucket without an object lock configuration.
fn lock_not_found(bucket: &str) -> BucketObjectLockConfigNotFound {
    BucketObjectLockConfigNotFound { bucket: bucket.to_string(), ..Default::default() }
}

/// A 400 for an invalid argument of the call.
fn bad_request(c: &AdminCall, bucket: &str, why: String) -> AdminErr {
    let err = InvalidArgument { bucket: bucket.to_string(), err: Some(anyhow!(why).into()), ..Default::default() };
    c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_BAD_REQUEST, Some(&anyhow::Error::from(err))))
}

/// The replication validation error of an error.
fn validation_err(c: &AdminCall, err: &Error) -> AdminErr {
    c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_VALIDATION_ERROR, Some(err)))
}

/// 200 with the JSON of the value, in the encoding of the original.
fn json_reply<T: serde::Serialize>(c: &AdminCall, v: &T) -> AdminResult {
    match gojson::to_vec(v) {
        Ok(body) => c.ok_bytes(body),
        Err(err) => Err(c.fail_err(&Error::from(err))),
    }
}

/// The date before which the objects are sent again: `older-than` (a duration; as in the original its nanoseconds are
/// divided by 24 to give the days).
fn reset_before_date(c: &AdminCall, bucket: &str) -> Step<Timestamp> {
    let duration_str = c.form("older-than");
    if duration_str.is_empty() {
        return Ok(utc_now());
    }
    let d = s3lite_time::parse_signed_duration(&duration_str).map_err(|err| {
        let err = InvalidArgument {
            bucket: bucket.to_string(),
            err: Some(anyhow!("invalid query parameter older-than {} for {} : {}", duration_str, bucket, err).into()),
            ..Default::default()
        };
        c.fail_api(to_api_error(&c.ctx, anyhow::Error::from(err)))
    })?;
    Ok(utc_now().add_date(0, 0, -(d.as_nanos() / 24)))
}

/// The ARN of the one remote target the reset applies to.
fn resync_target_arn(c: &AdminCall, config: &replication::Config, (bucket, arn): (&str, &str)) -> Step<String> {
    let (has_arn, has_existing_obj_enabled) = config.has_existing_object_replication(arn);
    if !has_arn {
        return Err(c.fail(ERR_REMOTE_TARGET_NOT_FOUND_ERROR));
    }
    if !has_existing_obj_enabled {
        return Err(c.fail(ERR_REPLICATION_NO_EXISTING_OBJECTS));
    }
    let opts = replication::ObjectOpts {
        op_type: replication::RESYNC_REPLICATION_TYPE,
        target_arn: arn.to_string(),
        ..Default::default()
    };
    let tgt_arns = config.filter_target_arns(&opts);
    if tgt_arns.is_empty() {
        let why = format!("Remote target ARN {arn} missing or ineligible for replication resync");
        return Err(bad_request(c, bucket, why));
    }
    if tgt_arns.len() > 1 && arn.is_empty() {
        return Err(bad_request(c, bucket, "ARN should be specified for replication reset".to_string()));
    }
    Ok(tgt_arns[0].clone())
}

/// The per-target status document of a resync status.
fn resync_info(brs: &BucketReplicationResyncStatus, arn: &str) -> ResyncTargetsInfo {
    let target = |(tarn, st): (&String, &TargetReplicationResyncStatus)| ResyncTarget {
        arn: tarn.clone(),
        reset_id: st.resync_id.clone(),
        start_time: st.start_time,
        end_time: st.last_update,
        resync_status: st.resync_status.string(),
        replicated_size: st.replicated_size,
        replicated_count: st.replicated_count,
        failed_size: st.failed_size,
        failed_count: st.failed_count,
        bucket: st.bucket.clone(),
        object: st.object.clone(),
        ..Default::default()
    };
    let wanted = brs.targets_map.iter().filter(|(tarn, _)| arn.is_empty() || *tarn == arn);
    ResyncTargetsInfo { targets: wanted.map(target).collect() }
}

/// The object the credentials check writes and removes on the target.
pub(crate) fn replication_validation_object(app: &'static AppState, rule: &replication::Rule) -> String {
    pathx::join(&[rule.prefix().as_str(), SYS_RESERVED_BUCKET, app.rt.local_node_name_hex.read().as_str(), "deleteme"])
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
fn probe_failure(c: &AdminCall, (bucket, obj): (&str, &str), err: &Error, what: &str) -> Step<()> {
    if is_replication_permission_check(&object_err_view(err, &[bucket, obj])) {
        return Ok(());
    }
    Err(c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_VALIDATION_ERROR, Some(&anyhow!("{what}: {err}")))))
}

/// The target of the rule must be object lock enabled when the source is.
async fn check_target_lock(c: &AdminCall, clnt: &TargetClient) -> Step<()> {
    let (lock, ..) = clnt.get_object_lock_config(&c.ctx, &clnt.bucket).await.map_err(|err| validation_err(c, &err))?;
    if lock != objectlock::ENABLED {
        let why = anyhow!("target bucket {} is not object lock enabled", clnt.bucket);
        return Err(c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_DESTINATION_MISSING_LOCK, Some(&why))));
    }
    Ok(())
}

/// The target of the rule must be versioned.
async fn check_target_versioning(c: &AdminCall, clnt: &TargetClient) -> Step<()> {
    let vcfg = clnt.get_bucket_versioning(&c.ctx, &clnt.bucket).await.map_err(|err| validation_err(c, &err))?;
    if !vcfg.enabled() {
        let why = anyhow!("target bucket {} is not versioned", clnt.bucket);
        return Err(c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR, Some(&why))));
    }
    Ok(())
}

/// Fakes a PutObject and the removals on the target of the rule to validate the permissions of the replication user.
async fn probe_permissions(c: &AdminCall, bucket: &str, clnt: &TargetClient, obj: &str) -> Step<()> {
    let buf: Vec<u8> = b"a".repeat(8);
    let core = s3c::Core { client: clnt.client.clone() };
    let reader = std::io::Cursor::new(buf.clone());
    let size = buf.len() as i64;
    let ui = match core.put_object(&c.ctx, &clnt.bucket, obj, reader, size, "", "", probe_put_options()).await {
        Ok(ui) => ui,
        Err(err) => {
            probe_failure(c, (bucket, obj), &err, "s3:ReplicateObject permissions missing for replication user")?;
            s3c::UploadInfo::default()
        }
    };
    let removed = core.remove_object(&c.ctx, &clnt.bucket, obj, probe_remove_options(ui.version_id.clone(), true)).await;
    if let Err(err) = removed {
        probe_failure(c, (bucket, obj), &err, "s3:ReplicateDelete permissions missing for replication user")?;
    }
    // fake a versioned delete - to ensure deny policies are not in place
    let removed = core.remove_object(&c.ctx, &clnt.bucket, obj, probe_remove_options(ui.version_id, false)).await;
    if let Err(err) = removed {
        let what = "s3:ReplicateDelete/s3:DeleteObject permissions missing for replication user";
        probe_failure(c, (bucket, obj), &err, what)?;
    }
    Ok(())
}

impl AdminAPIHandlers {
    /// The replication config of the bucket (the error of the S3 API when there is none).
    async fn bucket_replication_config(&self, c: &AdminCall, bucket: &str) -> Step<Arc<replication::Config>> {
        let found = self.app.buckets.bucket_metadata_sys.get_replication_config(&c.ctx, bucket).await;
        found.map(|(config, _)| config).map_err(|err| c.fail_s3(&err))
    }

    // ResetBucketReplicationStartHandler - PUT /api/v1/buckets/{bucket}/replication/reset?arn=&older-than=&reset-id=:
    // starts a replication reset for all objects in a bucket which qualify for replication and re-syncs the object(s)
    // to the target, provided ExistingObjectReplication is enabled for the qualifying rule. It is meant for situations
    // where the remote target is entirely lost and previously replicated objects need to be re-synced. If a resync is
    // already in progress it answers an error.
    pub(crate) async fn reset_bucket_replication_start_handler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let object_api = c.auth_bucket(policy::RESET_BUCKET_REPLICATION_STATE_ACTION, &bucket).await?;
        let before = reset_before_date(&c, &bucket)?;
        self.existing_bucket(&c, &object_api, &bucket).await?;
        let config = self.bucket_replication_config(&c, &bucket).await?;
        let arn = c.form("arn");
        let tgt_arn = resync_target_arn(&c, &config, (&bucket, &arn))?;
        let reset_id = Some(c.form("reset-id")).filter(|id| !id.is_empty()).unwrap_or_else(must_get_uuid);
        let plan = ResetPlan { bucket, arn, tgt_arn, reset_id, before };
        self.update_reset_target(&c, &plan).await?;
        self.start_resync(&c, object_api, &plan).await?;
        let target = ResyncTarget { arn: plan.tgt_arn, reset_id: plan.reset_id, ..Default::default() };
        json_reply(&c, &ResyncTargetsInfo { targets: vec![target] })
    }

    /// Marks the remote target with the reset and saves the targets of the bucket.
    async fn update_reset_target(&self, c: &AdminCall, plan: &ResetPlan) -> Step<()> {
        let repl = &self.app.repl;
        let mut target = repl.bucket_target_sys.get_remote_bucket_target_by_arn(&c.ctx, &plan.bucket, &plan.tgt_arn);
        target.reset_before_date = plan.before;
        target.reset_id = plan.reset_id.clone();
        if let Err(err) = repl.bucket_target_sys.set_target(&c.ctx, &plan.bucket, &target, true).await {
            let api_err = if s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&err).is_some() {
                ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_REMOTE_CONNECTION_ERROR, Some(&err))
            } else {
                to_api_error(&c.ctx, err)
            };
            return Err(c.fail_api(api_err));
        }
        self.save_bucket_targets(c, &plan.bucket).await
    }

    /// Starts the resync of the bucket to the target.
    async fn start_resync(&self, c: &AdminCall, object_api: Arc<dyn ObjectLayer>, plan: &ResetPlan) -> Step<()> {
        let Some(pool) = self.app.repl.replication_pool.get_value().await else {
            return Err(c.fail(ERR_SERVER_NOT_INITIALIZED));
        };
        let opts = ResyncOpts {
            bucket: plan.bucket.clone(),
            arn: plan.arn.clone(),
            resync_id: plan.reset_id.clone(),
            resync_before: plan.before,
        };
        pool.resyncer.start(&c.ctx, object_api, opts).await.map_err(|err| bad_request(c, &plan.bucket, err.to_string()))
    }

    // ResetBucketReplicationStatusHandler - GET /api/v1/buckets/{bucket}/replication/reset-status?arn=: the status of
    // the replication reset of the bucket, for the remote target `arn` (all of them without it).
    pub(crate) async fn reset_bucket_replication_status_handler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let arn = c.form("arn");
        let object_api = c.auth_bucket(policy::RESET_BUCKET_REPLICATION_STATE_ACTION, &bucket).await?;
        self.existing_bucket(&c, &object_api, &bucket).await?;
        self.bucket_replication_config(&c, &bucket).await?;
        let brs = load_bucket_resync_metadata(&c.ctx, &bucket, object_api).await.map_err(|err| {
            bad_request(&c, &bucket, format!("replication resync status not available for {arn} ({err})"))
        })?;
        json_reply(&c, &resync_info(&brs, &arn))
    }

    // GetBucketReplicationMetricsHandler - GET /api/v1/buckets/{bucket}/replication/metrics: the replication metrics of
    // the bucket.
    pub(crate) async fn get_bucket_replication_metrics_handler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let object_api = c.auth_bucket(policy::GET_REPLICATION_CONFIGURATION_ACTION, &bucket).await?;
        self.existing_bucket(&c, &object_api, &bucket).await?;
        self.bucket_replication_config(&c, &bucket).await?;
        let mut stats = current_replication_stats(&self.app.repl).get_latest_replication_stats(&bucket).await;
        let bw_rpt = self.app.notify.notification_sys.get_bandwidth_reports(&c.ctx, &[bucket]).await;
        for (opts, bw) in bw_rpt.bucket_stats.iter().filter(|(opts, _)| !opts.replication_arn.is_empty()) {
            if let Some(st) = stats.replication_stats.stats.get_mut(&opts.replication_arn) {
                st.band_width_limit_in_bytes_per_second = bw.limit_in_bytes_per_second;
                st.current_bandwidth_in_bytes_per_second = bw.current_bandwidth_in_bytes_per_second;
            }
        }
        let boot = chrono::DateTime::<chrono::Utc>::from(*self.app.life.boot_time);
        stats.uptime = utc_now().timestamp() - boot.timestamp();
        json_reply(&c, &stats)
    }

    // ValidateBucketReplicationCredsHandler - GET /api/v1/buckets/{bucket}/replication/check: validates the replication
    // credentials of the rules of the bucket against their targets.
    pub(crate) async fn validate_bucket_replication_creds_handler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let object_api = c.auth_bucket(policy::GET_REPLICATION_CONFIGURATION_ACTION, &bucket).await?;
        let info = object_api.get_bucket_info(&c.ctx, &bucket, BucketOptions::default()).await;
        info.map_err(|err| validation_err(&c, &err))?;
        if !self.app.buckets.bucket_versioning_sys.enabled(&bucket).await {
            return Err(c.fail(ERR_REPLICATION_NEEDS_VERSIONING_ERROR));
        }
        let found = self.app.buckets.bucket_metadata_sys.get_replication_config(&c.ctx, &bucket).await;
        let (config, _) = found.map_err(|err| {
            c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_CONFIGURATION_NOT_FOUND_ERROR, Some(&err)))
        })?;
        let lock_enabled = self.source_lock_enabled(&c, &bucket).await?;
        let same_target = self.checked_destination(&c, &bucket, &config).await?;
        config.ensure_valid(&bucket, same_target).map_err(|err| validation_err(&c, &err))?;
        for rule in config.rules.iter().filter(|rule| rule.status != replication::DISABLED) {
            self.check_rule_target(&c, &bucket, rule, (same_target, lock_enabled)).await?;
        }
        c.ok()
    }

    /// Whether object lock is enabled on the source bucket.
    async fn source_lock_enabled(&self, c: &AdminCall, bucket: &str) -> Step<bool> {
        match self.app.buckets.bucket_metadata_sys.get_object_lock_config(bucket).await {
            Ok((lcfg, _)) => Ok(lcfg.enabled()),
            Err(err) if s3lite_errkit::has(&err, &lock_not_found(bucket)) => Ok(false),
            Err(err) => Err(validation_err(c, &err)),
        }
    }

    /// Validates the destination of the replication config (with the remote bucket): whether it is the same server.
    async fn checked_destination(&self, c: &AdminCall, bucket: &str, config: &replication::Config) -> Step<bool> {
        let opts = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };
        let (same_target, api_err) = validate_replication_destination(self.app, &c.ctx, bucket, config, Some(&opts)).await;
        if api_err != *NO_ERROR {
            return Err(c.fail_api(api_err));
        }
        Ok(same_target)
    }

    /// Checks the target of one rule: lock, versioning and the permissions of the replication user.
    async fn check_rule_target(
        &self,
        c: &AdminCall,
        bucket: &str,
        rule: &replication::Rule,
        flags: (bool, bool), // the target is the same server, the source has object lock
    ) -> Step<()> {
        let (same_target, lock_enabled) = flags;
        let Some(clnt) = self.app.repl.bucket_target_sys.get_remote_target_client(bucket, &rule.destination.bucket) else {
            let why = anyhow!("replication config with rule ID {} has a stale target", rule.id);
            return Err(c.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REMOTE_TARGET_NOT_FOUND_ERROR, Some(&why))));
        };
        if lock_enabled {
            check_target_lock(c, &clnt).await?;
        }
        check_target_versioning(c, &clnt).await?;
        if same_target && bucket == clnt.bucket {
            return Err(c.fail(ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE));
        }
        probe_permissions(c, bucket, &clnt, &replication_validation_object(self.app, rule)).await
    }
}
