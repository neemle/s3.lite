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
use crate::cmd::admin_bucket_handlers::apply_document::{bad_request, json_reply, reset_before_date, resync_target_arn, validation_err};
use crate::cmd::admin_bucket_handlers::probe_options::{check_target_lock, check_target_versioning, probe_permissions, replication_validation_object, resync_info};
use crate::cmd::admin_bucket_handlers::step::Step;
use crate::cmd::admin_bucket_handlers::reset_plan::ResetPlan;

impl AdminAPIHandlers {
/// The replication config of the bucket (the error of the S3 API when there is none).
    pub(super) async fn bucket_replication_config(&self, call: &AdminCall, bucket: &str) -> Step<Arc<replication::Config>> {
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
    pub(super) async fn update_reset_target(&self, call: &AdminCall, plan: &ResetPlan) -> Step<()> {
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
    pub(super) async fn start_resync(&self, call: &AdminCall, object_api: Arc<dyn ObjectLayer>, plan: &ResetPlan) -> Step<()> {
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
    pub(super) async fn checked_destination(&self, call: &AdminCall, bucket: &str, config: &replication::Config) -> Step<bool> {
        let options = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };
        let (same_target, api_err) = validate_replication_destination(self.app, &call.ctx, bucket, config, Some(&options)).await;
        if api_err != *NO_ERROR {
            return Err(call.fail_api(api_err));
        }
        Ok(same_target)
    }

/// Checks the target of one rule: lock, versioning and the permissions of the replication user.
    pub(super) async fn check_rule_target(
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
