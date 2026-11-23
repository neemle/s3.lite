use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use crate::{admin_types, s3_client};
use s3lite_ctx::Ctx;
use crate::bucket_targets::constants::DEFAULT_HEALTH_CHECK_DURATION;
use crate::bucket_targets::url_health::url_host;
use crate::bucket_targets::arn_target::ArnTarget;
use crate::bucket_targets::bucket_target_sys::BucketTargetSys;
use crate::bucket_targets::target_health::TargetHealth;

impl BucketTargetSys {
    /// heartBeat performs liveness check on remote endpoints.
    pub async fn heart_beat(&self, ctx: Ctx) {
        let health_check_timer = tokio::time::sleep(DEFAULT_HEALTH_CHECK_DURATION);
        tokio::pin!(health_check_timer);
        loop {
            tokio::select! {
                _ = &mut health_check_timer => {
                    self.check_endpoints(&ctx).await;
                    health_check_timer.as_mut().reset(tokio::time::Instant::now() + DEFAULT_HEALTH_CHECK_DURATION);
                }
                _ = ctx.cancelled() => {
                    return;
                }
            }
        }
    }

    /// Probes all known endpoints and replaces the health map with what they answered.
    pub async fn check_endpoints(&self, ctx: &Ctx) {
        let endpoints: Vec<admin_types::ServerProperties> = {
            let _guard = self.h_mutex.read();
            self.hc.lock().values().map(|health| admin_types::ServerProperties { endpoint: health.endpoint.clone(), scheme: health.scheme.clone(), ..Default::default() }).collect()
        };
        if endpoints.is_empty() {
            return;
        }

        // context.WithTimeout(ctx, 30*time.Second)
        let check_ctx = ctx.to_token();
        let timeout_ctx = check_ctx.clone();
        let timeout = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            timeout_ctx.cancel();
        });
        let mut refreshed: HashMap<String, EpHealth> = HashMap::with_capacity(endpoints.len());
        let start = std::time::Instant::now();

        let mut receiver = self.hc_client.alive(&check_ctx, endpoints);
        while let Some(result) = receiver.recv().await {
            let host = url_host(&result.endpoint);
            let previous = {
                let _guard = self.h_mutex.read();
                self.hc.lock().get(&host).cloned()
            };
            refreshed.insert(host, Self::updated_health(previous, &result, start.elapsed()));
        }
        // cancel()
        timeout.abort();
        check_ctx.cancel();
        let _guard = self.h_mutex.write();
        *self.hc.lock() = refreshed;
    }

    /// The health of an endpoint after a probe: how long it has been offline in total, when it was last online and its latency.
    pub(super) fn updated_health(previous: Option<EpHealth>, result: &TargetHealth, elapsed: Duration) -> EpHealth {
        let offline_duration = previous.as_ref().map_or_else(Duration::default, |known| {
            let is_down_or_changed = known.online != result.online || !result.online;
            if is_down_or_changed && !msgp::time_is_go_zero(&known.last_hc_at) {
                (Timestamp::now() - known.last_hc_at).to_std().unwrap_or_default() + known.offline_duration
            } else {
                known.offline_duration
            }
        });
        let previous = previous.unwrap_or_default();
        let last_online = if result.online { Timestamp::now() } else { previous.last_online };
        let mut latency = previous.latency;
        latency.update(elapsed);
        EpHealth {
            endpoint: url_host(&result.endpoint),
            scheme: result.endpoint.scheme().to_string(),
            online: result.online,
            last_online,
            offline_duration,
            last_hc_at: Timestamp::now(),
            latency,
        }
    }

    /// periodically rebuild the healthCheck map from list of targets to clear
    /// out stale endpoints
    pub fn reload_health_checkers(&self, ctx: &Ctx) {
        let targets = self.list_targets(ctx, "", "");
        let _guard = self.h_mutex.write();
        let mut health = self.hc.lock();
        let mut rebuilt: HashMap<String, EpHealth> = HashMap::new();
        for target in &targets {
            rebuilt.entry(target.endpoint.clone()).or_insert_with(|| Self::rebuilt_health(target, health.get(&target.endpoint)));
        }
        // swap out the map
        *health = rebuilt;
    }

    pub(super) fn rebuilt_health(target: &admin_types::BucketTarget, previous: Option<&EpHealth>) -> EpHealth {
        let mut health = EpHealth { online: true, endpoint: target.endpoint.clone(), scheme: if target.secure { "https" } else { "http" }.to_string(), ..Default::default() };
        if let Some(previous) = previous {
            health.last_online = previous.last_online;
            health.offline_duration = previous.offline_duration;
            health.last_hc_at = previous.last_hc_at;
            health.latency = previous.latency.clone();
        }
        health
    }

    pub fn health_stats(&self) -> HashMap<String, EpHealth> {
        let _guard = self.h_mutex.read();
        self.hc.lock().clone()
    }

    /// ListTargets lists bucket targets across tenant or for individual bucket, and returns
    /// results filtered by arnType
    pub fn list_targets(&self, ctx: &Ctx, bucket: &str, arn_type: &str) -> Vec<admin_types::BucketTarget> {
        let health = self.health_stats();
        let has_type = |target: &&admin_types::BucketTarget| target.type_.to_string() == arn_type || arn_type.is_empty();

        if !bucket.is_empty() {
            return match self.list_bucket_targets(ctx, bucket) {
                Ok(bucket_targets) => bucket_targets.targets.iter().filter(has_type).map(|target| Self::with_health(target, &health)).collect(),
                Err(_) => Vec::new(),
            };
        }
        let _guard = self.r_lock();
        self.targets_map.lock().values().flatten().filter(has_type).map(|target| Self::with_health(target, &health)).collect()
    }

    /// A copy of the target with the health of its endpoint.
    pub(super) fn with_health(target: &admin_types::BucketTarget, health: &HashMap<String, EpHealth>) -> admin_types::BucketTarget {
        let mut target = target.clone();
        if let Some(endpoint_health) = health.get(&target.url().host) {
            target.total_downtime = endpoint_health.offline_duration;
            target.online = endpoint_health.online;
            target.last_online = endpoint_health.last_online;
            target.latency = admin_types::LatencyStat { curr: endpoint_health.latency.curr, avg: endpoint_health.latency.avg, max: endpoint_health.latency.peak };
        }
        target.duplicate()
    }

    /// ListBucketTargets - gets list of bucket targets for this bucket.
    pub fn list_bucket_targets(&self, _ctx: &Ctx, bucket: &str) -> Result<admin_types::BucketTargets> {
        let _guard = self.r_lock();

        let targets = self.targets_map.lock().get(bucket).cloned();
        if let Some(targets) = targets {
            return Ok(admin_types::BucketTargets { targets });
        }
        Err(BucketRemoteTargetNotFound { bucket: bucket.to_string(), ..Default::default() }.into())
    }

    /// Delete clears targets present for a bucket
    pub fn delete(&self, bucket: &str) {
        let _guard = self.lock_exclusive();
        let mut targets_map = self.targets_map.lock();
        let Some(targets) = targets_map.get(bucket).cloned() else {
            return;
        };
        for target in &targets {
            self.arn_remotes_map.lock().remove(&target.arn);
        }
        targets_map.remove(bucket);
    }

    /// SetTarget - sets a new S3 client target for this bucket.
    pub async fn set_target(&self, ctx: &Ctx, bucket: &str, target: &admin_types::BucketTarget, update: bool) -> Result<()> {
        if !target.type_.is_valid() && !update {
            return Err(BucketRemoteArnTypeInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
        }
        let client = match self.build_remote_target_client(target) {
            Ok(client) => client,
            Err(err) => {
                return Err(BucketRemoteTargetNotFound { bucket: target.target_bucket.clone(), err: Some(err.into()), ..Default::default() }.into());
            }
        };
        self.validate_remote_bucket(ctx, &client, bucket, target).await?;
        self.check_target_alive(ctx, target).await?;
        self.store_target(bucket, target, update, client)
    }

    /// Validates if the credentials of the target are ok and that the remote bucket exists, and is versioned for replication.
    pub(super) async fn validate_remote_bucket(&self, ctx: &Ctx, client: &TargetClient, bucket: &str, target: &admin_types::BucketTarget) -> Result<()> {
        let connection_error = |err: Error| -> Error {
            RemoteTargetConnectionErr { bucket: target.target_bucket.clone(), access_key: target.credentials.access_key.clone(), err: Some(err.into()), ..Default::default() }.into()
        };
        let exists = match client.bucket_exists(ctx, &target.target_bucket).await {
            Ok(exists) => exists,
            Err(err) if s3_client::to_error_response(&err).code == "NoSuchBucket" => {
                return Err(BucketRemoteTargetNotFound { bucket: target.target_bucket.clone(), err: Some(err.into()), ..Default::default() }.into());
            }
            Err(err) => return Err(connection_error(err)),
        };
        if !exists {
            return Err(BucketRemoteTargetNotFound { bucket: target.target_bucket.clone(), ..Default::default() }.into());
        }
        if target.type_ != admin_types::REPLICATION_SERVICE {
            return Ok(());
        }
        if !self.buckets.bucket_versioning_sys.enabled(bucket).await {
            return Err(BucketReplicationSourceNotVersioned { bucket: bucket.to_string(), ..Default::default() }.into());
        }
        let versioning = client.get_bucket_versioning(ctx, &target.target_bucket).await.map_err(connection_error)?;
        if !versioning.enabled() {
            return Err(BucketRemoteTargetNotVersioned { bucket: target.target_bucket.clone(), ..Default::default() }.into());
        }
        Ok(())
    }

    /// Checks if the target is a s3.lite server and alive.
    pub(super) async fn check_target_alive(&self, ctx: &Ctx, target: &admin_types::BucketTarget) -> Result<()> {
        // context.WithTimeout(ctx, 3*time.Second)
        let check_ctx = ctx.to_token();
        let timeout_ctx = check_ctx.clone();
        let timeout = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            timeout_ctx.cancel();
        });
        let scheme = if target.secure { "https" } else { "http" };
        let server = admin_types::ServerProperties { endpoint: target.endpoint.clone(), scheme: scheme.to_string(), ..Default::default() };
        let result = self.hc_client.alive(&check_ctx, vec![server]).recv().await.unwrap();

        // cancel()
        timeout.abort();
        check_ctx.cancel();
        if let Some(err) = result.error {
            return Err(RemoteTargetConnectionErr { bucket: target.target_bucket.clone(), err: Some(err.into()), access_key: target.credentials.access_key.clone(), ..Default::default() }.into());
        }
        if !result.online {
            let err = anyhow!("Health check timed out after 3 seconds");
            return Err(RemoteTargetConnectionErr { err: Some(err.into()), ..Default::default() }.into());
        }
        Ok(())
    }

    /// Stores the target with the targets of the bucket and registers its client.
    pub(super) fn store_target(&self, bucket: &str, target: &admin_types::BucketTarget, update: bool, client: TargetClient) -> Result<()> {
        let _guard = self.lock_exclusive();

        let mut targets_map = self.targets_map.lock();
        let merged = Self::merged_targets(&targets_map.get(bucket).cloned().unwrap_or_default(), target, update)?;
        targets_map.insert(bucket.to_string(), merged);
        self.arn_remotes_map.lock().insert(target.arn.clone(), ArnTarget { client: Some(Arc::new(client)), ..Default::default() });
        self.update_bandwidth_limit(bucket, &target.arn, target.bandwidth_limit);
        Ok(())
    }
}
