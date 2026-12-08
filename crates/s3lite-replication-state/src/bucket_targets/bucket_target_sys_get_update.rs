use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use crate::*;
use crate::prelude::*;
use crate::{admin_types, s3_client};
use crate::s3_client::credentials;
use crate::bucket_targets::constants::DEFAULT_HEALTH_CHECK_DURATION;
use crate::bucket_targets::url_health::{generate_arn, url_host};
use crate::bucket_targets::arn_target::ArnTarget;
use crate::bucket_targets::bucket_target_sys::BucketTargetSys;

impl BucketTargetSys {
    /// UpdateAllTargets updates target to reflect metadata updates
    pub fn update_all_targets(&self, bucket: &str, tgts: Option<&admin_types::BucketTargets>) {
        // TODO(port): `if sys == nil { return }` -- receiver can't be nil in Rust
        let _guard = self.lock_exclusive();

        // Remove existingtarget and arn association
        let mut targets_map = self.targets_map.lock();
        if let Some(stale_targets) = targets_map.get(bucket).cloned() {
            for stale in &stale_targets {
                self.arn_remotes_map.lock().remove(&stale.arn);
            }
            targets_map.remove(bucket);
        }

        let Some(tgts) = tgts else {
            return;
        };
        for target in &tgts.targets {
            let Ok(target_client) = self.build_remote_target_client(target) else {
                continue;
            };
            self.arn_remotes_map.lock().insert(target.arn.clone(), ArnTarget { client: Some(Arc::new(target_client)), last_refresh: utc_now() });
            self.update_bandwidth_limit(bucket, &target.arn, target.bandwidth_limit);
        }

        if !tgts.empty() {
            targets_map.insert(bucket.to_string(), tgts.targets.clone());
        }
    }

    /// create S3 clients for buckets having remote targets
    pub fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        let config = match &metadata.bucket_target_config {
            None => return,
            Some(config) if config.empty() => return,
            Some(config) => config,
        };
        let _guard = self.lock_exclusive();
        for target in &config.targets {
            let target_client = match self.build_remote_target_client(target) {
                Ok(client) => client,
                Err(error) => {
                    repl_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                    continue;
                }
            };
            self.arn_remotes_map.lock().insert(target.arn.clone(), ArnTarget { client: Some(Arc::new(target_client)), ..Default::default() });
            self.update_bandwidth_limit(bucket, &target.arn, target.bandwidth_limit);
        }
        self.targets_map.lock().insert(bucket.to_string(), config.targets.clone());
    }

    /// Returns a S3 client Client configured to access remote host described in replication target config.
    pub fn build_remote_target_client(&self, target_config: &admin_types::BucketTarget) -> Result<TargetClient> {
        let config = target_config.credentials.clone();
        let creds = credentials::new_static_v4(&config.access_key, &config.secret_key, "");

        let api = s3_client::new(
            &target_config.endpoint,
            s3_client::Options {
                creds: creds,
                secure: target_config.secure,
                region: target_config.region.clone(),
                transport: self.repl.remote_target_transport.clone(),
                ..Default::default()
            },
        )?;
        api.set_app_info(REPLICATION_APP_NAME.get(), &format!("{} {}", RELEASE_TAG, target_config.arn));

        let mut hc_duration = DEFAULT_HEALTH_CHECK_DURATION;
        if target_config.health_check_duration >= Duration::from_nanos(1) {
            // require minimum health check duration of 1 sec.
            hc_duration = target_config.health_check_duration;
        }
        let target_client = TargetClient {
            client: api,
            health_check_duration: hc_duration,
            replicate_sync: target_config.replication_sync,
            bucket: target_config.target_bucket.clone(),
            storage_class: target_config.storage_class.clone(),
            disable_proxy: target_config.disable_proxy,
            arn: target_config.arn.clone(),
            reset_id: target_config.reset_id.clone(),
            endpoint: target_config.endpoint.clone(),
            secure: target_config.secure,
        };
        Ok(target_client)
    }

    /// getRemoteARN gets existing ARN for an endpoint or generates a new one.
    pub fn get_remote_arn(&self, bucket: &str, target: Option<&admin_types::BucketTarget>, depl_id: &str) -> (String, bool) {
        let arn = String::new();
        let exists = false;
        let Some(target) = target else { return (arn, exists) };
        let _guard = self.r_lock();
        let existing = self.targets_map.lock().get(bucket).cloned().unwrap_or_default();
        let known = existing.iter().find(|known| {
            known.type_ == target.type_ && known.target_bucket == target.target_bucket && target.url().to_string() == known.url().to_string() && known.credentials.access_key == target.credentials.access_key
        });
        if let Some(known) = known {
            return (known.arn.clone(), true);
        }
        if !target.type_.is_valid() {
            return (arn, exists);
        }
        (generate_arn(target, depl_id), false)
    }

    /// getRemoteARNForPeer returns the remote target for a peer site in site replication
    pub fn get_remote_arn_for_peer(&self, bucket: &str, peer: &admin_types::PeerInfo) -> String {
        let _guard = self.r_lock();
        let targets = self.targets_map.lock().get(bucket).cloned().unwrap_or_default();
        let peer_url = url::Url::parse(&peer.endpoint).ok();
        let (peer_host, peer_scheme) = match &peer_url {
            Some(parsed) => (url_host(parsed), parsed.scheme().to_string()),
            None => (String::new(), String::new()),
        };
        let matching = targets.iter().find(|target| {
            target.source_bucket == bucket
                && target.target_bucket == bucket
                && target.endpoint == peer_host
                && target.secure == (peer_scheme == "https")
                && target.type_ == admin_types::REPLICATION_SERVICE
        });
        matching.map(|target| target.arn.clone()).unwrap_or_default()
    }
}

/// The application name of the client of a replication target: `{vendor}-replication-target`.
pub(crate) static REPLICATION_APP_NAME: Ident = Ident::name("-replication-target");
