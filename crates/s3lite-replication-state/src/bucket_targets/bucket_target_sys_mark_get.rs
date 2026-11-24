use crate::*;
use crate::prelude::*;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::bucket_targets::arn_target::ArnTarget;
use crate::bucket_targets::arn_errs::ArnErrs;
use crate::bucket_targets::bucket_target_sys::BucketTargetSys;

impl BucketTargetSys {
    /// The targets of a bucket with the new target added or, on update, replacing the one with its ARN.
    pub(super) fn merged_targets(current: &[admin_types::BucketTarget], target: &admin_types::BucketTarget, update: bool) -> Result<Vec<admin_types::BucketTarget>> {
        let mut merged: Vec<admin_types::BucketTarget> = Vec::with_capacity(current.len() + 1);
        let mut found = false;
        for existing in current {
            let is_same_target = (existing.type_ == target.type_) & (existing.arn == target.arn);
            // fail if endpoint is already present in list of targets and not a matching ARN
            let is_endpoint_taken = (existing.type_ == target.type_) & !is_same_target & (existing.endpoint == target.endpoint);
            if (is_same_target && !update) || is_endpoint_taken {
                return Err(BucketRemoteAlreadyExists { bucket: existing.target_bucket.clone(), ..Default::default() }.into());
            }
            if is_same_target {
                found = true;
            }
            merged.push(if is_same_target { target.clone() } else { existing.clone() });
        }
        if !found && !update {
            merged.push(target.clone());
        }
        Ok(merged)
    }

    pub fn update_bandwidth_limit(&self, bucket: &str, arn: &str, limit: i64) {
        let replication = &self.repl;
        if limit == 0 {
            replication.bucket_monitor.delete_bucket_throttle(bucket, arn);
            return;
        }
        // Setup bandwidth throttling

        replication.bucket_monitor.set_bandwidth_limit(bucket, arn, limit);
    }
}

impl BucketTargetSys {
    /// RemoveTarget - removes a remote bucket target for this source bucket.
    pub async fn remove_target(&self, ctx: &Ctx, bucket: &str, arn_str: &str) -> Result<()> {
        if arn_str.is_empty() {
            return Err(BucketRemoteArnInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
        }

        let Ok(arn) = admin_types::parse_arn(arn_str) else {
            return Err(BucketRemoteArnInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
        };

        if arn.type_ == admin_types::REPLICATION_SERVICE {
            self.refuse_removal_in_use(ctx, bucket, arn_str).await?;
        }

        // delete ARN type from list of matching targets
        let _guard = self.lock_exclusive();
        let mut targets_map = self.targets_map.lock();
        let Some(current) = targets_map.get(bucket).cloned() else {
            return Err(BucketRemoteTargetNotFound { bucket: bucket.to_string(), ..Default::default() }.into());
        };
        let remaining: Vec<admin_types::BucketTarget> = current.iter().filter(|target| target.arn != arn_str).cloned().collect();
        if remaining.len() == current.len() {
            return Err(BucketRemoteTargetNotFound { bucket: bucket.to_string(), ..Default::default() }.into());
        }
        targets_map.insert(bucket.to_string(), remaining);
        self.arn_remotes_map.lock().remove(arn_str);
        self.update_bandwidth_limit(bucket, arn_str, 0);
        Ok(())
    }

    /// Rejects the removal of a remote target that the replication configuration still uses.
    pub(super) async fn refuse_removal_in_use(&self, ctx: &Ctx, bucket: &str, arn_str: &str) -> Result<()> {
        let Ok(Some(config)) = get_replication_config(self.buckets, ctx, bucket).await else {
            return Ok(());
        };
        let is_named = config
            .filter_target_arns(&replication::ObjectOpts { op_type: replication::ALL_REPLICATION_TYPE, ..Default::default() })
            .into_iter()
            .any(|target_arn| target_arn == arn_str || config.role_arn == arn_str);
        let is_registered = {
            let _guard = self.r_lock();
            self.arn_remotes_map.lock().contains_key(arn_str)
        };
        if is_named && is_registered {
            return Err(BucketRemoteRemoveDisallowed { bucket: bucket.to_string(), ..Default::default() }.into());
        }
        Ok(())
    }

    pub fn mark_refresh_in_progress(&self, _bucket: &str, arn: &str) {
        let _guard = self.a_mutex.write();
        let mut errs_map = self.arn_errs_map.lock();
        if !errs_map.contains_key(arn) {
            errs_map.insert(arn.to_string(), ArnErrs { update_in_progress: true, count: 1 });
        }
    }

    pub fn mark_refresh_done(&self, _bucket: &str, arn: &str) {
        let _guard = self.a_mutex.write();
        if let Some(errs) = self.arn_errs_map.lock().get_mut(arn) {
            errs.update_in_progress = false;
        }
    }

    pub fn is_reloading_target(&self, _bucket: &str, arn: &str) -> bool {
        let _guard = self.a_mutex.read();
        self.arn_errs_map.lock().get(arn).is_some_and(|errs| errs.update_in_progress)
    }

    pub fn inc_target_err(&self, _bucket: &str, arn: &str) {
        let _guard = self.a_mutex.write();
        if let Some(errs) = self.arn_errs_map.lock().get_mut(arn) {
            errs.count += 1;
        }
    }

    /// GetRemoteTargetClient returns S3 client for replication target instance
    pub fn get_remote_target_client(&self, bucket: &str, arn: &str) -> Option<Arc<TargetClient>> {
        let target: ArnTarget = {
            let _guard = self.r_lock();
            self.arn_remotes_map.lock().get(arn).cloned().unwrap_or_default()
        };
        if target.client.is_some() {
            return target.client;
        }
        // lazy refresh remote targets, right before the lookup fails
        let is_refresh_due = (target.last_refresh == *TIME_SENTINEL) | (target.last_refresh < utc_now() - std::time::Duration::from_secs(300));
        if !self.is_reloading_target(bucket, arn) && is_refresh_due {
            self.mark_refresh_in_progress(bucket, arn);
            self.refresh_in_background(bucket, arn);
        }
        self.inc_target_err(bucket, arn);
        None
    }

    /// GetBucketTargetsConfig is async while the lookup is sync (all callers are sync): the lazy refresh runs as a
    /// background task, and the refresh benefits the next lookup.
    pub(super) fn refresh_in_background(&self, bucket: &str, arn: &str) {
        let (replication, buckets) = (self.repl, self.buckets);
        let (bucket, arn) = (bucket.to_string(), arn.to_string());
        tokio::spawn(async move {
            if let Ok(targets) = buckets.bucket_metadata_sys.get_bucket_targets_config(&bucket).await {
                replication.targets().update_all_targets(&bucket, Some(&*targets));
            }
            replication.targets().mark_refresh_done(&bucket, &arn);
        });
    }

    /// GetRemoteBucketTargetByArn returns BucketTarget for a ARN
    pub fn get_remote_bucket_target_by_arn(&self, _ctx: &Ctx, bucket: &str, arn: &str) -> admin_types::BucketTarget {
        let _guard = self.r_lock();
        let found = self.targets_map.lock().get(bucket).and_then(|targets| targets.iter().find(|target| target.arn == arn)).map(|target| {
            let mut copy = target.duplicate();
            copy.credentials = target.credentials.clone();
            copy
        });
        found.unwrap_or_default()
    }
}
