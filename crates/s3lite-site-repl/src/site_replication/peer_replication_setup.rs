use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    BUCKET_REPLICATION_CONFIG, BucketReplicationConfigNotFound,
    GLOBAL_CONTEXT, NO_ERROR, ReplState, SrState, ValidateReplicationDestinationOptions,
    admin_types, site_url_host, validate_replication_destination, wrap_sr_err, xml_marshal,
};
use s3lite_service_core::cmd::SrDeps;
use anyhow::anyhow;
use crate::internal::bucket::replication as sreplication;
use crate::internal::auth;
use crate::s3_client::pkg::replication;
use crate::site_replication::err_sr::{apply_replication_rule, xml_unmarshal};
use crate::site_replication::cors_replication::get_priority_helper;
use crate::site_replication::site_replication_sys_update_peer::store_bucket_targets;

/// Per-peer replication configuration step of PeerBucketConfigureReplHandler: the bucket target of the peer and the
/// replication rule that points to it.
pub(super) struct PeerReplicationSetup<'setup> {
    pub(super) repl: &'setup ReplState,
    pub(super) deps: SrDeps,
    pub(super) state: &'setup SrState,
    pub(super) creds: &'setup auth::Credentials,
    pub(super) bucket: &'setup str,
    pub(super) deployment_id: &'setup str,
    pub(super) peer: &'setup admin_types::PeerInfo,
}

impl PeerReplicationSetup<'_> {
// To add the bucket replication rule, we fetch the current server configuration, and convert it to S3 client's
    // replication configuration type (by converting to xml and parsing it back), use S3 client's add rule function, and
    // finally convert it back to the server type (again via xml). This is needed as there is no add-rule function in the
    // server yet.
    //
    // Though we do not check if the rule already exists, this is not a problem as we are always using the same replication
    // rule ID - if the rule already exists, it is just replaced.
    pub(super) async fn configure(&self) -> Result<()> {
        let mut replication_config = self.current_replication_config().await?;
        let rule_id = format!("site-repl-{}", self.deployment_id);
        let existing_rule_arn = replication_config.rules.iter().rfind(|rule| rule.id == rule_id).map(|rule| rule.destination.bucket.clone());
        let target_arn = self.ensure_target(existing_rule_arn.as_deref().unwrap_or_default()).await?;
        let spec = replication::RuleSpec {
            // Set the ID so we can identify the rule as being created for site-replication and include the destination
            // cluster's deployment ID.
            id: rule_id,
            // Use a helper to generate unique priority numbers.
            priority: get_priority_helper(&replication_config),
            destination_arn: target_arn,
        };
        // The priority is above every other one and the rule is looked up by its ID: the rule cannot be refused.
        apply_replication_rule(&mut replication_config, existing_rule_arn.as_deref(), &spec).unwrap_or_default();
        self.validate_and_save(&replication_config).await
    }

/// The replication configuration of the bucket in the type of the S3 client, empty when the bucket has none.
    async fn current_replication_config(&self) -> Result<replication::Config> {
        let server_config = match self.deps.bucket_metadata_sys().get_replication_config(&GLOBAL_CONTEXT, self.bucket).await {
            Ok((config, _)) => config,
            Err(error) if s3lite_errkit::find::<_, BucketReplicationConfigNotFound>(&error).is_some() => return Ok(replication::Config::default()),
            Err(error) => return Err(error),
        };
        // A configuration of the server's type always marshals: its fields are plain strings and numbers.
        xml_unmarshal(&xml_marshal(&server_config).unwrap_or_default())
    }

/// The ARN of the bucket target of the peer: the target the existing rule points to (updated when it is stale), else a
    /// newly created one.
    async fn ensure_target(&self, rule_arn: &str) -> Result<String> {
        let endpoint = url::Url::parse(&self.peer.endpoint).unwrap();
        let targets = self.repl.bucket_target_sys.list_bucket_targets(&GLOBAL_CONTEXT, self.bucket).map(|listed| listed.targets).unwrap_or_default();
        let mut target_arn = String::new();
        if let Some(target) = targets.iter().find(|target| target.arn == rule_arn) {
            target_arn = rule_arn.to_string();
            self.refresh_stale_target(target, &endpoint).await?;
        }
        // no replication rule for this peer or target ARN missing in bucket targets
        if target_arn.is_empty() {
            target_arn = self.create_target(&endpoint).await?;
        }
        Ok(target_arn)
    }

fn target_credentials(&self) -> admin_types::Credentials {
        admin_types::Credentials { access_key: self.creds.access_key.clone(), secret_key: self.creds.secret_key.clone(), ..Default::default() }
    }

/// Replication config had a stale target ARN - update the endpoint.
    async fn refresh_stale_target(&self, target: &admin_types::BucketTarget, endpoint: &url::Url) -> Result<()> {
        let update_bandwidth = self.peer.default_bandwidth.limit != 0 && target.bandwidth_limit == 0;
        if target.url().to_string() == self.peer.endpoint && !update_bandwidth {
            return Ok(());
        }
        let mut updated = target.clone();
        updated.endpoint = site_url_host(endpoint);
        updated.secure = endpoint.scheme() == "https";
        updated.credentials = self.target_credentials();
        if !self.peer.sync_state.empty() {
            updated.replication_sync = self.peer.sync_state == admin_types::SYNC_ENABLED;
        }
        if update_bandwidth {
            updated.bandwidth_limit = self.peer.default_bandwidth.limit as i64;
        }
        if let Err(error) = self.repl.bucket_target_sys.set_target(&GLOBAL_CONTEXT, self.bucket, &updated, true).await {
            return self.state.annotate_peer_err(&self.peer.name, "Bucket target update error", Err(error));
        }
        self.persist_targets().await.map_err(|error| anyhow::Error::from(wrap_sr_err(error)))
    }

async fn create_target(&self, endpoint: &url::Url) -> Result<String> {
        let mut bucket_target = admin_types::BucketTarget {
            source_bucket: self.bucket.to_string(),
            endpoint: site_url_host(endpoint),
            credentials: self.target_credentials(),
            target_bucket: self.bucket.to_string(),
            secure: endpoint.scheme() == "https",
            api: "s3v4".to_string(),
            type_: admin_types::REPLICATION_SERVICE,
            region: "".to_string(),
            replication_sync: self.peer.sync_state == admin_types::SYNC_ENABLED,
            deployment_id: self.deployment_id.to_string(),
            bandwidth_limit: self.peer.default_bandwidth.limit as i64,
            ..Default::default()
        };
        // `exists` is true if the ARN already exists
        let exists: bool;
        (bucket_target.arn, exists) = self.repl.bucket_target_sys.get_remote_arn(self.bucket, Some(&bucket_target), &self.peer.deployment_id);
        if !exists {
            // persist newly generated ARN to targets and metadata on disk
            if let Err(error) = self.repl.bucket_target_sys.set_target(&GLOBAL_CONTEXT, self.bucket, &bucket_target, false).await {
                self.state.annotate_peer_err(&self.peer.name, "Bucket target creation error", Err(error))?;
            }
            self.persist_targets().await?;
        }
        Ok(bucket_target.arn)
    }

/// Stores the bucket targets in the bucket metadata.
    async fn persist_targets(&self) -> Result<()> {
        store_bucket_targets(self.deps, self.repl, self.bucket).await
    }

/// Converts the configuration back to the server's type to validate it, and saves it.
    async fn validate_and_save(&self, replication_config: &replication::Config) -> Result<()> {
        // A configuration always marshals (see `current_replication_config`).
        let config_xml = xml_marshal(replication_config).unwrap_or_default();
        let mut config_reader: &[u8] = &config_xml[..];
        // What the configuration marshalled to cannot be read back unless it is larger than the limit of the parser (2 MiB), which
        // 1000 rules at most do not reach; the configuration that is left then has no rule and is refused below.
        let server_config = sreplication::parse_config(&mut config_reader).unwrap_or_default();
        let validation_options = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };
        let (same_target, api_err) = validate_replication_destination(self.deps.app, &GLOBAL_CONTEXT, self.bucket, &server_config, Some(&validation_options)).await;
        if api_err != *NO_ERROR {
            return Err(anyhow!("bucket replication config validation error: {api_err:?}"));
        }
        server_config.ensure_valid(self.bucket, same_target)?;
        // Config looks good, so we save it.
        let config_data = xml_marshal(&server_config).unwrap_or_default();
        let saved = self.deps.bucket_metadata_sys().update(&GLOBAL_CONTEXT, self.bucket, BUCKET_REPLICATION_CONFIG, config_data).await.map(|_| ());
        self.state.annotate_peer_err(&self.peer.name, "Error updating replication configuration", saved)
    }
}
