//! The bucket quota and the remote replication targets of a bucket: `/api/v1/buckets/{bucket}/quota` and
//! `/api/v1/buckets/{bucket}/replication-targets`.
use super::super::rest_kit::{AdminCall, AdminErr, AdminResult};
use super::super::*;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;

/// The largest body of a quota or remote target document.
const maxTargetBodySize: usize = 1 << 20;

/// The query of the request as values (the update operations of a remote target are query keys).
pub fn queryValues(c: &AdminCall) -> s3lite_urlkit::Values {
    s3lite_urlkit::ParseQueryPartial(c.r.uri.query().unwrap_or("")).0
}

/// Overlays the operation `op` of an update of a remote target on the stored target `stored`.
pub fn applyTargetUpdate(stored: &mut admin_types::BucketTarget, update: &admin_types::BucketTarget, op: admin_types::TargetUpdateType, siteReplication: bool) {
    match op {
        // credentials are updated in bucket replication only: the site replicator credentials are never shown
        admin_types::CredentialsUpdateType if !siteReplication => {
            stored.Credentials = update.Credentials.clone();
            stored.TargetBucket = update.TargetBucket.clone();
            stored.Secure = update.Secure;
            stored.Endpoint = update.Endpoint.clone();
        }
        admin_types::SyncUpdateType => stored.ReplicationSync = update.ReplicationSync,
        admin_types::ProxyUpdateType => stored.DisableProxy = update.DisableProxy,
        admin_types::PathUpdateType => stored.Path = update.Path.clone(),
        admin_types::BandwidthLimitUpdateType => stored.BandwidthLimit = update.BandwidthLimit,
        admin_types::HealthCheckDurationUpdateType => stored.HealthCheckDuration = update.HealthCheckDuration,
        _ => {}
    }
}

impl adminAPIHandlers {
    /// Fails with the error of the object layer when the bucket does not exist.
    pub(super) async fn existingBucket(&self, c: &AdminCall, objectAPI: &Arc<dyn ObjectLayer>, bucket: &str) -> std::result::Result<(), AdminErr> {
        match objectAPI.GetBucketInfo(&c.ctx, bucket, BucketOptions::default()).await {
            Ok(_) => Ok(()),
            Err(err) => Err(c.fail_api(toAPIError(&c.ctx, err))),
        }
    }

    // PutBucketQuotaConfigHandler - PUT /api/v1/buckets/{bucket}/quota
    // Places a quota configuration on the bucket: the quota is applied by default to enforce the total quota of the bucket.
    pub(crate) async fn PutBucketQuotaConfigHandler(&self, mut c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::SetBucketQuotaAdminAction).await?;
        let bucket = pathClean(&c.form("bucket"));
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        let data = c.body(maxTargetBodySize).await?.to_vec();
        parseBucketQuota(&bucket, &data).map_err(|err| c.fail_api(toAPIError(&c.ctx, err)))?;
        let updatedAt = self.app.buckets.bucket_metadata_sys.Update(&c.ctx, &bucket, bucketQuotaConfigFile, data.clone()).await.map_err(|err| c.fail_api(toAPIError(&c.ctx, err)))?;
        let bucketMeta = admin_types::SRBucketMeta { Type: admin_types::SRBucketMetaTypeQuotaConfig.into(), Bucket: bucket, Quota: data, UpdatedAt: updatedAt, ..Default::default() };
        replLogIf(&c.ctx, self.app.repl.site_replication_sys.BucketMetaHook(bucketMeta).await.err(), &[]);
        c.ok()
    }

    // GetBucketQuotaConfigHandler - GET /api/v1/buckets/{bucket}/quota
    pub async fn GetBucketQuotaConfigHandler(&self, c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::GetBucketQuotaAdminAction).await?;
        let bucket = pathClean(&c.form("bucket"));
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        let (config, _) = self.app.buckets.bucket_metadata_sys.GetQuotaConfig(&c.ctx, &bucket).await.map_err(|err| c.fail_err(&err))?;
        c.ok_json(&config)
    }

    // SetRemoteTargetHandler - PUT /api/v1/buckets/{bucket}/replication-targets: sets (or with `update=true` updates) a
    // remote target of the bucket and answers its ARN.
    pub(crate) async fn SetRemoteTargetHandler(&self, mut c: AdminCall) -> AdminResult {
        let bucket = pathClean(&c.form("bucket"));
        let update = c.form("update") == "true";
        let (objectAPI, _) = c.auth(policy::SetBucketTargetAction).await?;
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        let mut target = self.parseRemoteTarget(&mut c, &bucket).await?;
        if !update {
            let exists: bool; // true if the ARN exists already
            (target.Arn, exists) = self.app.repl.bucket_target_sys.getRemoteARN(&bucket, Some(&target), "");
            if exists && !target.Arn.is_empty() {
                return c.ok_json(&serde_json::json!({ "arn": target.Arn })); // the pre-existing ARN
            }
        }
        if target.Arn.is_empty() {
            return Err(c.fail(ErrAdminConfigBadJSON));
        }
        if self.app.repl.site_replication_sys.isEnabled() && !update {
            return Err(c.fail(ErrRemoteTargetDenyAddError));
        }
        if update {
            target = self.updatedRemoteTarget(&c, &bucket, &target)?;
        }
        self.storeRemoteTarget(&c, &bucket, update, target).await
    }

    /// The remote target of the request body, for the bucket.
    async fn parseRemoteTarget(&self, c: &mut AdminCall, bucket: &str) -> std::result::Result<admin_types::BucketTarget, AdminErr> {
        let body = c.body(maxTargetBodySize).await?;
        let mut target: admin_types::BucketTarget = serde_json::from_slice(&body).map_err(|err| c.fail_api(errorCodes.ToAPIErrWithErr(ErrAdminConfigBadJSON, Some(&Error::from(err)))))?;
        let sameTarget = isLocalHost(&target.URL().Hostname(), &target.URL().Port(), &self.app.rt.srv_port.read()).unwrap_or(false);
        if sameTarget && bucket == target.TargetBucket {
            return Err(c.fail(ErrBucketRemoteIdenticalToSource));
        }
        target.SourceBucket = bucket.to_string();
        Ok(target)
    }

    /// The stored remote target with the updates of the request (the operations named in the query) overlaid.
    fn updatedRemoteTarget(&self, c: &AdminCall, bucket: &str, update: &admin_types::BucketTarget) -> std::result::Result<admin_types::BucketTarget, AdminErr> {
        let mut stored = self.app.repl.bucket_target_sys.GetRemoteBucketTargetByArn(&c.ctx, bucket, &update.Arn);
        if stored.Empty() {
            return Err(c.fail(ErrRemoteTargetNotFoundError));
        }
        let siteReplication = self.app.repl.site_replication_sys.isEnabled();
        for op in admin_types::GetTargetUpdateOps(&queryValues(c)) {
            applyTargetUpdate(&mut stored, update, op, siteReplication);
        }
        Ok(stored)
    }

    /// Sets the target, saves the targets of the bucket and answers the ARN.
    async fn storeRemoteTarget(&self, c: &AdminCall, bucket: &str, update: bool, target: admin_types::BucketTarget) -> AdminResult {
        // enforce minimum bandwidth limit as 100MBps
        if target.BandwidthLimit > 0 && target.BandwidthLimit < 100 * 1000 * 1000 {
            return Err(c.fail(ErrReplicationBandwidthLimitError));
        }
        if let Err(err) = self.app.repl.bucket_target_sys.SetTarget(&c.ctx, bucket, &target, update).await {
            let apiErr = if s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&err).is_some() {
                errorCodes.ToAPIErrWithErr(ErrReplicationRemoteConnectionError, Some(&err))
            } else {
                toAPIError(&c.ctx, err)
            };
            return Err(c.fail_api(apiErr));
        }
        self.saveBucketTargets(c, bucket).await?;
        c.ok_json(&serde_json::json!({ "arn": target.Arn }))
    }

    /// Saves the targets of the bucket in its metadata.
    pub(super) async fn saveBucketTargets(&self, c: &AdminCall, bucket: &str) -> std::result::Result<(), AdminErr> {
        let targets = self.app.repl.bucket_target_sys.ListBucketTargets(&c.ctx, bucket).map_err(|err| c.fail_api(toAPIError(&c.ctx, err)))?;
        let tgtBytes = serde_json::to_vec(&targets).map_err(|err| c.fail_api(errorCodes.ToAPIErrWithErr(ErrAdminConfigBadJSON, Some(&Error::from(err)))))?;
        self.app.buckets.bucket_metadata_sys.Update(&c.ctx, bucket, bucketTargetsFile, tgtBytes).await.map_err(|err| c.fail_api(toAPIError(&c.ctx, err)))?;
        Ok(())
    }

    // ListRemoteTargetsHandler - GET /api/v1/buckets/{bucket}/replication-targets: the remote targets of the bucket, or with
    // `type` only those of that ARN type.
    pub(crate) async fn ListRemoteTargetsHandler(&self, c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::GetBucketTargetAction).await?;
        let bucket = pathClean(&c.form("bucket"));
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        self.app.buckets.bucket_metadata_sys.GetBucketTargetsConfig(&bucket).await.map_err(|err| c.fail_err(&err))?;
        let targets = self.app.repl.bucket_target_sys.ListTargets(&c.ctx, &bucket, &c.form("type"));
        if targets.is_empty() {
            return c.ok_bytes(b"null".to_vec()); // no targets: null, as before
        }
        c.ok_json(&targets)
    }

    // RemoveRemoteTargetHandler - DELETE /api/v1/buckets/{bucket}/replication-targets?arn=: removes the target with the ARN.
    pub(crate) async fn RemoveRemoteTargetHandler(&self, c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::SetBucketTargetAction).await?;
        let bucket = pathClean(&c.form("bucket"));
        self.existingBucket(&c, &objectAPI, &bucket).await?;
        self.app.repl.bucket_target_sys.RemoveTarget(&c.ctx, &bucket, &c.form("arn")).await.map_err(|err| c.fail_api(toAPIError(&c.ctx, err)))?;
        self.saveBucketTargets(&c, &bucket).await?;
        c.ok()
    }
}
