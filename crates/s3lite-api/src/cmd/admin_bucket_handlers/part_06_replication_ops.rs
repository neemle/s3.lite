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
    tgtArn: String,
    resetID: String,
    before: Timestamp,
}

/// The error of a bucket without an object lock configuration.
fn lockNotFound(bucket: &str) -> BucketObjectLockConfigNotFound {
    BucketObjectLockConfigNotFound { Bucket: bucket.to_string(), ..Default::default() }
}

/// A 400 for an invalid argument of the call.
fn badRequest(c: &AdminCall, bucket: &str, why: String) -> AdminErr {
    let err = InvalidArgument { Bucket: bucket.to_string(), Err: Some(anyhow!(why).into()), ..Default::default() };
    c.fail_api(errorCodes.ToAPIErrWithErr(ErrBadRequest, Some(&anyhow::Error::from(err))))
}

/// The replication validation error of an error.
fn validationErr(c: &AdminCall, err: &Error) -> AdminErr {
    c.fail_api(errorCodes.ToAPIErrWithErr(ErrReplicationValidationError, Some(err)))
}

/// 200 with the JSON of the value, in the encoding of the original.
fn jsonReply<T: serde::Serialize>(c: &AdminCall, v: &T) -> AdminResult {
    match gojson::to_vec(v) {
        Ok(body) => c.ok_bytes(body),
        Err(err) => Err(c.fail_err(&Error::from(err))),
    }
}

/// The date before which the objects are sent again: `older-than` (a duration; as in the original its nanoseconds are
/// divided by 24 to give the days).
fn resetBeforeDate(c: &AdminCall, bucket: &str) -> Step<Timestamp> {
    let durationStr = c.form("older-than");
    if durationStr.is_empty() {
        return Ok(UTCNow());
    }
    let d = s3lite_time::parse_signed_duration(&durationStr).map_err(|err| {
        let err = InvalidArgument {
            Bucket: bucket.to_string(),
            Err: Some(anyhow!("invalid query parameter older-than {} for {} : {}", durationStr, bucket, err).into()),
            ..Default::default()
        };
        c.fail_api(toAPIError(&c.ctx, anyhow::Error::from(err)))
    })?;
    Ok(UTCNow().add_date(0, 0, -(d.as_nanos() / 24)))
}

/// The ARN of the one remote target the reset applies to.
fn resyncTargetArn(c: &AdminCall, config: &replication::Config, (bucket, arn): (&str, &str)) -> Step<String> {
    let (hasARN, hasExistingObjEnabled) = config.HasExistingObjectReplication(arn);
    if !hasARN {
        return Err(c.fail(ErrRemoteTargetNotFoundError));
    }
    if !hasExistingObjEnabled {
        return Err(c.fail(ErrReplicationNoExistingObjects));
    }
    let opts = replication::ObjectOpts {
        OpType: replication::ResyncReplicationType,
        TargetArn: arn.to_string(),
        ..Default::default()
    };
    let tgtArns = config.FilterTargetArns(&opts);
    if tgtArns.is_empty() {
        let why = format!("Remote target ARN {arn} missing or ineligible for replication resync");
        return Err(badRequest(c, bucket, why));
    }
    if tgtArns.len() > 1 && arn.is_empty() {
        return Err(badRequest(c, bucket, "ARN should be specified for replication reset".to_string()));
    }
    Ok(tgtArns[0].clone())
}

/// The per-target status document of a resync status.
fn resyncInfo(brs: &BucketReplicationResyncStatus, arn: &str) -> ResyncTargetsInfo {
    let target = |(tarn, st): (&String, &TargetReplicationResyncStatus)| ResyncTarget {
        Arn: tarn.clone(),
        ResetID: st.ResyncID.clone(),
        StartTime: st.StartTime,
        EndTime: st.LastUpdate,
        ResyncStatus: st.ResyncStatus.String(),
        ReplicatedSize: st.ReplicatedSize,
        ReplicatedCount: st.ReplicatedCount,
        FailedSize: st.FailedSize,
        FailedCount: st.FailedCount,
        Bucket: st.Bucket.clone(),
        Object: st.Object.clone(),
        ..Default::default()
    };
    let wanted = brs.TargetsMap.iter().filter(|(tarn, _)| arn.is_empty() || *tarn == arn);
    ResyncTargetsInfo { Targets: wanted.map(target).collect() }
}

/// The object the credentials check writes and removes on the target.
pub(crate) fn replicationValidationObject(app: &'static AppState, rule: &replication::Rule) -> String {
    pathx::join(&[rule.Prefix().as_str(), sysReservedBucket, app.rt.local_node_name_hex.read().as_str(), "deleteme"])
}

/// The options of the probe upload: a replica of a made-up version, flagged as a validity check.
fn probePutOptions() -> s3c::PutObjectOptions {
    s3c::PutObjectOptions {
        Internal: s3c::AdvancedPutOptions {
            SourceVersionID: mustGetUUID(),
            ReplicationStatus: s3c::ReplicationStatusReplica,
            SourceMTime: Timestamp::now(),
            ReplicationRequest: true, // tells a replication request from a mirroring client's
            ReplicationValidityCheck: true, // set this to validate the replication config
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The options of the probe delete (of the delete marker or of the version), flagged as a validity check.
fn probeRemoveOptions(versionID: String, deleteMarker: bool) -> s3c::RemoveObjectOptions {
    s3c::RemoveObjectOptions {
        VersionID: versionID,
        Internal: s3c::AdvancedRemoveOptions {
            ReplicationDeleteMarker: deleteMarker,
            ReplicationMTime: Timestamp::now(),
            ReplicationStatus: s3c::ReplicationStatusReplica,
            ReplicationRequest: true, // tells a replication request from a mirroring client's
            ReplicationValidityCheck: true, // set this to validate the replication config
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The error of a probe call fails the check unless it is the permission check of the replication.
fn probeFailure(c: &AdminCall, (bucket, obj): (&str, &str), err: &Error, what: &str) -> Step<()> {
    if isReplicationPermissionCheck(&objectErrView(err, &[bucket, obj])) {
        return Ok(());
    }
    Err(c.fail_api(errorCodes.ToAPIErrWithErr(ErrReplicationValidationError, Some(&anyhow!("{what}: {err}")))))
}

/// The target of the rule must be object lock enabled when the source is.
async fn checkTargetLock(c: &AdminCall, clnt: &TargetClient) -> Step<()> {
    let (lock, ..) = clnt.GetObjectLockConfig(&c.ctx, &clnt.Bucket).await.map_err(|err| validationErr(c, &err))?;
    if lock != objectlock::Enabled {
        let why = anyhow!("target bucket {} is not object lock enabled", clnt.Bucket);
        return Err(c.fail_api(errorCodes.ToAPIErrWithErr(ErrReplicationDestinationMissingLock, Some(&why))));
    }
    Ok(())
}

/// The target of the rule must be versioned.
async fn checkTargetVersioning(c: &AdminCall, clnt: &TargetClient) -> Step<()> {
    let vcfg = clnt.GetBucketVersioning(&c.ctx, &clnt.Bucket).await.map_err(|err| validationErr(c, &err))?;
    if !vcfg.Enabled() {
        let why = anyhow!("target bucket {} is not versioned", clnt.Bucket);
        return Err(c.fail_api(errorCodes.ToAPIErrWithErr(ErrRemoteTargetNotVersionedError, Some(&why))));
    }
    Ok(())
}

/// Fakes a PutObject and the removals on the target of the rule to validate the permissions of the replication user.
async fn probePermissions(c: &AdminCall, bucket: &str, clnt: &TargetClient, obj: &str) -> Step<()> {
    let buf: Vec<u8> = b"a".repeat(8);
    let core = s3c::Core { Client: clnt.Client.clone() };
    let reader = std::io::Cursor::new(buf.clone());
    let size = buf.len() as i64;
    let ui = match core.PutObject(&c.ctx, &clnt.Bucket, obj, reader, size, "", "", probePutOptions()).await {
        Ok(ui) => ui,
        Err(err) => {
            probeFailure(c, (bucket, obj), &err, "s3:ReplicateObject permissions missing for replication user")?;
            s3c::UploadInfo::default()
        }
    };
    let removed = core.RemoveObject(&c.ctx, &clnt.Bucket, obj, probeRemoveOptions(ui.VersionID.clone(), true)).await;
    if let Err(err) = removed {
        probeFailure(c, (bucket, obj), &err, "s3:ReplicateDelete permissions missing for replication user")?;
    }
    // fake a versioned delete - to ensure deny policies are not in place
    let removed = core.RemoveObject(&c.ctx, &clnt.Bucket, obj, probeRemoveOptions(ui.VersionID, false)).await;
    if let Err(err) = removed {
        let what = "s3:ReplicateDelete/s3:DeleteObject permissions missing for replication user";
        probeFailure(c, (bucket, obj), &err, what)?;
    }
    Ok(())
}

impl adminAPIHandlers {
    /// The replication config of the bucket (the error of the S3 API when there is none).
    async fn bucketReplicationConfig(&self, c: &AdminCall, bucket: &str) -> Step<Arc<replication::Config>> {
        let found = self.app.buckets.bucket_metadata_sys.GetReplicationConfig(&c.ctx, bucket).await;
        found.map(|(config, _)| config).map_err(|err| c.fail_s3(&err))
    }

    // ResetBucketReplicationStartHandler - PUT /api/v1/buckets/{bucket}/replication/reset?arn=&older-than=&reset-id=:
    // starts a replication reset for all objects in a bucket which qualify for replication and re-syncs the object(s)
    // to the target, provided ExistingObjectReplication is enabled for the qualifying rule. It is meant for situations
    // where the remote target is entirely lost and previously replicated objects need to be re-synced. If a resync is
    // already in progress it answers an error.
    pub(crate) async fn ResetBucketReplicationStartHandler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let objectAPI = c.auth_bucket(policy::ResetBucketReplicationStateAction, &bucket).await?;
        let before = resetBeforeDate(&c, &bucket)?;
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        let config = self.bucketReplicationConfig(&c, &bucket).await?;
        let arn = c.form("arn");
        let tgtArn = resyncTargetArn(&c, &config, (&bucket, &arn))?;
        let resetID = Some(c.form("reset-id")).filter(|id| !id.is_empty()).unwrap_or_else(mustGetUUID);
        let plan = ResetPlan { bucket, arn, tgtArn, resetID, before };
        self.updateResetTarget(&c, &plan).await?;
        self.startResync(&c, objectAPI, &plan).await?;
        let target = ResyncTarget { Arn: plan.tgtArn, ResetID: plan.resetID, ..Default::default() };
        jsonReply(&c, &ResyncTargetsInfo { Targets: vec![target] })
    }

    /// Marks the remote target with the reset and saves the targets of the bucket.
    async fn updateResetTarget(&self, c: &AdminCall, plan: &ResetPlan) -> Step<()> {
        let repl = &self.app.repl;
        let mut target = repl.bucket_target_sys.GetRemoteBucketTargetByArn(&c.ctx, &plan.bucket, &plan.tgtArn);
        target.ResetBeforeDate = plan.before;
        target.ResetID = plan.resetID.clone();
        if let Err(err) = repl.bucket_target_sys.SetTarget(&c.ctx, &plan.bucket, &target, true).await {
            let apiErr = if s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&err).is_some() {
                errorCodes.ToAPIErrWithErr(ErrReplicationRemoteConnectionError, Some(&err))
            } else {
                toAPIError(&c.ctx, err)
            };
            return Err(c.fail_api(apiErr));
        }
        self.saveBucketTargets(c, &plan.bucket).await
    }

    /// Starts the resync of the bucket to the target.
    async fn startResync(&self, c: &AdminCall, objectAPI: Arc<dyn ObjectLayer>, plan: &ResetPlan) -> Step<()> {
        let Some(pool) = self.app.repl.replication_pool.Get().await else {
            return Err(c.fail(ErrServerNotInitialized));
        };
        let opts = resyncOpts {
            bucket: plan.bucket.clone(),
            arn: plan.arn.clone(),
            resyncID: plan.resetID.clone(),
            resyncBefore: plan.before,
        };
        pool.resyncer.start(&c.ctx, objectAPI, opts).await.map_err(|err| badRequest(c, &plan.bucket, err.to_string()))
    }

    // ResetBucketReplicationStatusHandler - GET /api/v1/buckets/{bucket}/replication/reset-status?arn=: the status of
    // the replication reset of the bucket, for the remote target `arn` (all of them without it).
    pub(crate) async fn ResetBucketReplicationStatusHandler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let arn = c.form("arn");
        let objectAPI = c.auth_bucket(policy::ResetBucketReplicationStateAction, &bucket).await?;
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        self.bucketReplicationConfig(&c, &bucket).await?;
        let brs = loadBucketResyncMetadata(&c.ctx, &bucket, objectAPI).await.map_err(|err| {
            badRequest(&c, &bucket, format!("replication resync status not available for {arn} ({err})"))
        })?;
        jsonReply(&c, &resyncInfo(&brs, &arn))
    }

    // GetBucketReplicationMetricsHandler - GET /api/v1/buckets/{bucket}/replication/metrics: the replication metrics of
    // the bucket.
    pub(crate) async fn GetBucketReplicationMetricsHandler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let objectAPI = c.auth_bucket(policy::GetReplicationConfigurationAction, &bucket).await?;
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        self.bucketReplicationConfig(&c, &bucket).await?;
        let mut stats = currentReplicationStats(&self.app.repl).getLatestReplicationStats(&bucket).await;
        let bwRpt = self.app.notify.notification_sys.GetBandwidthReports(&c.ctx, &[bucket]).await;
        for (opts, bw) in bwRpt.BucketStats.iter().filter(|(opts, _)| !opts.ReplicationARN.is_empty()) {
            if let Some(st) = stats.ReplicationStats.Stats.get_mut(&opts.ReplicationARN) {
                st.BandWidthLimitInBytesPerSecond = bw.LimitInBytesPerSecond;
                st.CurrentBandwidthInBytesPerSecond = bw.CurrentBandwidthInBytesPerSecond;
            }
        }
        let boot = chrono::DateTime::<chrono::Utc>::from(*self.app.life.boot_time);
        stats.Uptime = UTCNow().timestamp() - boot.timestamp();
        jsonReply(&c, &stats)
    }

    // ValidateBucketReplicationCredsHandler - GET /api/v1/buckets/{bucket}/replication/check: validates the replication
    // credentials of the rules of the bucket against their targets.
    pub(crate) async fn ValidateBucketReplicationCredsHandler(&self, c: AdminCall) -> AdminResult {
        let bucket = c.form("bucket");
        let objectAPI = c.auth_bucket(policy::GetReplicationConfigurationAction, &bucket).await?;
        let info = objectAPI.GetBucketInfo(&c.ctx, &bucket, BucketOptions::default()).await;
        info.map_err(|err| validationErr(&c, &err))?;
        if !self.app.buckets.bucket_versioning_sys.Enabled(&bucket).await {
            return Err(c.fail(ErrReplicationNeedsVersioningError));
        }
        let found = self.app.buckets.bucket_metadata_sys.GetReplicationConfig(&c.ctx, &bucket).await;
        let (config, _) = found.map_err(|err| {
            c.fail_api(errorCodes.ToAPIErrWithErr(ErrReplicationConfigurationNotFoundError, Some(&err)))
        })?;
        let lockEnabled = self.sourceLockEnabled(&c, &bucket).await?;
        let sameTarget = self.checkedDestination(&c, &bucket, &config).await?;
        config.Validate(&bucket, sameTarget).map_err(|err| validationErr(&c, &err))?;
        for rule in config.Rules.iter().filter(|rule| rule.Status != replication::Disabled) {
            self.checkRuleTarget(&c, &bucket, rule, (sameTarget, lockEnabled)).await?;
        }
        c.ok()
    }

    /// Whether object lock is enabled on the source bucket.
    async fn sourceLockEnabled(&self, c: &AdminCall, bucket: &str) -> Step<bool> {
        match self.app.buckets.bucket_metadata_sys.GetObjectLockConfig(bucket).await {
            Ok((lcfg, _)) => Ok(lcfg.Enabled()),
            Err(err) if s3lite_errkit::has(&err, &lockNotFound(bucket)) => Ok(false),
            Err(err) => Err(validationErr(c, &err)),
        }
    }

    /// Validates the destination of the replication config (with the remote bucket): whether it is the same server.
    async fn checkedDestination(&self, c: &AdminCall, bucket: &str, config: &replication::Config) -> Step<bool> {
        let opts = validateReplicationDestinationOptions { CheckRemoteBucket: true, ..Default::default() };
        let (sameTarget, apiErr) = validateReplicationDestination(self.app, &c.ctx, bucket, config, Some(&opts)).await;
        if apiErr != *noError {
            return Err(c.fail_api(apiErr));
        }
        Ok(sameTarget)
    }

    /// Checks the target of one rule: lock, versioning and the permissions of the replication user.
    async fn checkRuleTarget(
        &self,
        c: &AdminCall,
        bucket: &str,
        rule: &replication::Rule,
        flags: (bool, bool), // the target is the same server, the source has object lock
    ) -> Step<()> {
        let (sameTarget, lockEnabled) = flags;
        let Some(clnt) = self.app.repl.bucket_target_sys.GetRemoteTargetClient(bucket, &rule.Destination.Bucket) else {
            let why = anyhow!("replication config with rule ID {} has a stale target", rule.ID);
            return Err(c.fail_api(errorCodes.ToAPIErrWithErr(ErrRemoteTargetNotFoundError, Some(&why))));
        };
        if lockEnabled {
            checkTargetLock(c, &clnt).await?;
        }
        checkTargetVersioning(c, &clnt).await?;
        if sameTarget && bucket == clnt.Bucket {
            return Err(c.fail(ErrBucketRemoteIdenticalToSource));
        }
        probePermissions(c, bucket, &clnt, &replicationValidationObject(self.app, rule)).await
    }
}
