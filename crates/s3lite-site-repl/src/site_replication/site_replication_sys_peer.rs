use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    AuthCtx, BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE,
    BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, BUCKET_VERSIONING_CONFIG, BucketConfigChange,
    GLOBAL_CONTEXT, LDAP_USER_N, OBJECT_LOCK_CONFIG, ObjectLayer, ReplicationNote,
    RequestError, SiteClient, SrState, admin_types, canonical_bucket_policy,
    ensure_bucket_metadata_created, err_sr_invalid_request, get_token_signing_key,
    lock_bucket_metadata, log_bucket_config_replication, read_bucket_metadata, time_is_zero,
    wrap_sr_err,
};
use anyhow::anyhow;
use std::sync::Arc;
use crate::internal::auth;
use futures::FutureExt;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{apply_config_updates, apply_cors_update, decode_peer_payload, drop_cors_before_creation, replicated_config_updates, sr_object_lock_payload};
use crate::site_replication::cors_replication::{apply_bucket_cors_metadata, decode_cors_replication_payload, validate_cors_replication_payload};
use crate::site_replication::constants::REPLICATE_BUCKET_METADATA;
use crate::site_replication::cors_update::CorsUpdate;

impl SiteReplicationSys {
/// The credentials of an STS change once its session token is verified, and the LDAP user name when it is an LDAP session.
    pub(super) fn verified_sts_credentials(&self, sts_cred: &admin_types::SRSTSCredential) -> Result<(auth::Credentials, Option<String>)> {
        let secret_key = get_token_signing_key(&AuthCtx::of(self.deps().app)).map_err(err_sr_invalid_request)?;

        // Verify the session token of the stsCred
        let claims = auth::extract_claims(&sts_cred.session_token, &secret_key).map_err(|error| anyhow!("STS credential could not be verified: {error}"))?;

        let map_claims = claims.map();
        let expiry = auth::exp_to_int64(map_claims.get("exp").map_or(auth::ExpAny::Nil, auth::ExpAny::from)).map_err(|error| anyhow!("Expiry claim was not found: {map_claims:?}: {error}"))?;

        let cred = auth::Credentials {
            access_key: sts_cred.access_key.clone(),
            secret_key: sts_cred.secret_key.clone(),
            expiration: Timestamp(chrono::DateTime::from_timestamp(expiry, 0).unwrap()),
            session_token: sts_cred.session_token.clone(),
            parent_user: sts_cred.parent_user.clone(),
            status: auth::ACCOUNT_ON.to_string(),
            ..Default::default()
        };

        // Extract the username and lookup DN and groups in LDAP.
        let (ldap_user_name, is_ldap_sts) = claims.lookup(LDAP_USER_N);
        Ok((cred, is_ldap_sts.then_some(ldap_user_name)))
    }

/// BucketMetaHook - called when bucket meta changes happen and need to be
    /// replicated to peer clusters.
    pub async fn bucket_meta_hook(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        let deps = self.deps();
        // The change has already been applied to the local cluster at this
        // point, and only needs to be updated on all remote peer clusters.

        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }

        let item_ref = &item;
        let state_ref = &state;
        let conc_result = state
            .conc_do(
                deps.repl,
                None,
                Box::new(|deployment_id: String, peer: admin_types::PeerInfo| {
                    async move {
                        let site_client = state_ref.get_site_client(deps, &deployment_id).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
                        state_ref.annotate_peer_err(&peer.name, REPLICATE_BUCKET_METADATA, site_client.replicate_bucket_meta(item_ref.clone()).await)
                    }
                    .boxed()
                }),
                REPLICATE_BUCKET_METADATA,
            )
            .await;
        conc_result
    }

/// PeerBucketVersioningHandler - updates versioning config to local cluster.
    pub async fn peer_bucket_versioning_handler(&self, bucket: &str, versioning: Option<String>, updated_at: Timestamp) -> Result<()> {
        let data = decode_peer_payload(versioning.as_deref())?;
        self.update_bucket_config_from_peer(bucket, BUCKET_VERSIONING_CONFIG, data, updated_at).await
    }
}

impl SiteReplicationSys {
/// PeerBucketMetadataUpdateHandler - merges the bucket metadata, save and ping other nodes
    pub async fn peer_bucket_metadata_update_handler(&self, mut item: admin_types::SRBucketMeta) -> Result<()> {
        let object_api = self.object_layer()?;

        if item.bucket.is_empty() || time_is_zero(&item.updated_at) {
            return Err(wrap_sr_err(sentinel!(RequestError::InvalidArgument)).into());
        }

        let mut cors_config_data: Option<Vec<u8>> = None;
        if item.cors.is_some() {
            cors_config_data = decode_cors_replication_payload(item.cors.as_deref()).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
            validate_cors_replication_payload(cors_config_data.as_deref()).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
        }
        let (_lock_ctx, unlock) = lock_bucket_metadata(self.deps().app, &GLOBAL_CONTEXT, &object_api, &item.bucket)
            .await
            .map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
        let saved = self.merge_bucket_metadata(&object_api, &mut item, cors_config_data.as_deref()).await;
        unlock();
        if saved? {
            self.deps().notification_sys().load_bucket_metadata(&GLOBAL_CONTEXT, &item.bucket).await;
        }
        Ok(())
    }

/// Merges the event into the stored bucket metadata and saves it; whether anything was saved.
    pub(super) async fn merge_bucket_metadata(&self, object_api: &Arc<dyn ObjectLayer>, item: &mut admin_types::SRBucketMeta, cors_config_data: Option<&[u8]>) -> Result<bool> {
        let (mut metadata, read_err) = read_bucket_metadata(&GLOBAL_CONTEXT, object_api, &item.bucket).await;
        if let Some(error) = read_err {
            return Err(wrap_sr_err(error).into());
        }

        drop_cors_before_creation(item, metadata.created);

        let updates = replicated_config_updates(item)?;
        if !updates.is_empty()
            && let Err(error) = ensure_bucket_metadata_created(&GLOBAL_CONTEXT, object_api, &mut metadata).await
        {
            log_bucket_config_replication(&GLOBAL_CONTEXT, ReplicationNote { bucket: &item.bucket, file: "bulk", reason: "indeterminate", source_time: item.updated_at, created: metadata.created, detail: &error.to_string() });
            return Err(wrap_sr_err(error).into());
        }
        let configs_changed = apply_config_updates(item, &mut metadata, &updates)?;
        let cors_changed = apply_cors_update(item, &mut metadata, cors_config_data);
        if !configs_changed && !cors_changed {
            return Ok(false);
        }
        self.deps().bucket_metadata_sys().save_metadata(&GLOBAL_CONTEXT, object_api, &mut metadata).await?;
        Ok(true)
    }

/// Replaces one configuration document of a bucket with what a peer sent (a delete when it sent none).
    pub async fn update_bucket_config_from_peer(&self, bucket: &str, config_file: &str, data: Vec<u8>, updated_at: Timestamp) -> Result<()> {
        match self.deps().bucket_metadata_sys().update_and_parse_metadata(&GLOBAL_CONTEXT, BucketConfigChange::new(bucket, config_file, data).unparsed().at_source_time(updated_at)).await {
            (_, Some(error)) => Err(wrap_sr_err(error).into()),
            (_, None) => Ok(()),
        }
    }

/// PeerBucketPolicyHandler - copies/deletes policy to local cluster.
    pub async fn peer_bucket_policy_handler(&self, bucket: &str, bucket_policy: Option<policy::BucketPolicy>, updated_at: Timestamp) -> Result<()> {
        let data = match &bucket_policy {
            Some(bucket_policy) => canonical_bucket_policy(bucket_policy).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?.unwrap_or_default(),
            None => Vec::new(),
        };
        self.update_bucket_config_from_peer(bucket, BUCKET_POLICY_CONFIG, data, updated_at).await
    }

/// PeerBucketTaggingHandler - copies/deletes tags to local cluster.
    pub async fn peer_bucket_tagging_handler(&self, bucket: &str, tags: Option<String>, updated_at: Timestamp) -> Result<()> {
        let data = decode_peer_payload(tags.as_deref())?;
        self.update_bucket_config_from_peer(bucket, BUCKET_TAGGING_CONFIG, data, updated_at).await
    }
}

impl SiteReplicationSys {
pub async fn peer_bucket_object_lock_config_item(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        self.peer_bucket_object_lock_config_handler(&item.bucket, sr_object_lock_payload(item), item.updated_at).await
    }

/// PeerBucketObjectLockConfigHandler - sets object lock on local bucket.
    pub async fn peer_bucket_object_lock_config_handler(&self, bucket: &str, object_lock_data: Option<String>, updated_at: Timestamp) -> Result<()> {
        let data = decode_peer_payload(object_lock_data.as_deref())?;
        self.update_bucket_config_from_peer(bucket, OBJECT_LOCK_CONFIG, data, updated_at).await
    }

/// PeerBucketSSEConfigHandler - copies/deletes SSE config to local cluster.
    pub async fn peer_bucket_sse_config_handler(&self, bucket: &str, sse_config: Option<String>, updated_at: Timestamp) -> Result<()> {
        let data = decode_peer_payload(sse_config.as_deref())?;
        self.update_bucket_config_from_peer(bucket, BUCKET_SSE_CONFIG, data, updated_at).await
    }
}

impl SiteReplicationSys {
/// PeerBucketCorsConfigHandler - copies/deletes CORS config to local cluster.
    pub async fn peer_bucket_cors_config_handler(&self, bucket: &str, cors_config: Option<String>, updated_at: Timestamp) -> Result<()> {
        let object_api = self.object_layer()?;

        if bucket.is_empty() || time_is_zero(&updated_at) {
            return Err(wrap_sr_err(sentinel!(RequestError::InvalidArgument)).into());
        }

        let config_data = decode_cors_replication_payload(cors_config.as_deref()).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
        let update = CorsUpdate { bucket, config_data, source_updated_at: updated_at, local: false };
        apply_bucket_cors_metadata(self.deps(), &object_api, update).await.map(|_| ()).map_err(|error| wrap_sr_err(error).into())
    }

/// PeerBucketQuotaConfigHandler - copies/deletes policy to local cluster.
    pub async fn peer_bucket_quota_config_handler(&self, bucket: &str, quota: Option<admin_types::BucketQuota>, updated_at: Timestamp) -> Result<()> {
        let data = match &quota {
            Some(quota) => serde_json::to_vec(quota).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?,
            None => Vec::new(),
        };
        self.update_bucket_config_from_peer(bucket, BUCKET_QUOTA_CONFIG_FILE, data, updated_at).await
    }

/// PeerBucketLCConfigHandler - copies/deletes lifecycle config to local cluster
    pub async fn peer_bucket_lc_config_handler(&self, bucket: &str, exp_lc_config: Option<String>, updated_at: Timestamp) -> Result<()> {
        let metadata_sys = &self.deps().bucket_metadata_sys();
        // skip overwrite if local update is newer than peer update.
        if !time_is_zero(&updated_at) && metadata_sys.get_lifecycle_config(bucket).await.is_ok_and(|(config, _)| config.expiry_updated_at.is_some_and(|stamp| stamp > updated_at)) {
            return Ok(());
        }

        let result = match &exp_lc_config {
            Some(exp_lc_config) => metadata_sys.update_expiry_lc_config(&GLOBAL_CONTEXT, bucket, Some(exp_lc_config.as_str()), updated_at).await.map(|_| ()),
            // Delete ILM config
            None => metadata_sys.delete(&GLOBAL_CONTEXT, bucket, BUCKET_LIFECYCLE_CONFIG).await.map(|_| ()),
        };
        result.map_err(|error| wrap_sr_err(error).into())
    }

pub fn clone_state(&self) -> SrState {
        let _g = self.r_lock();
        let mut state = self.state.read().clone();
        state.peers = self.state.read().peers.clone();
        state
    }

pub fn state_snapshot(&self) -> (SrState, bool) {
        let _g = self.r_lock();
        if !*self.enabled.read() {
            return (SrState::default(), false);
        }
        let mut state = self.state.read().clone();
        state.peers = self.state.read().peers.clone();
        (state, true)
    }

pub async fn get_site_client(&self, deployment_id: &str) -> Result<SiteClient> {
        self.clone_state().get_site_client(self.deps(), deployment_id)
    }

pub async fn get_site_client_with_endpoint(&self, deployment_id: &str, endpoint: &str) -> Result<SiteClient> {
        self.clone_state().get_site_client_with_endpoint(self.deps(), deployment_id, endpoint)
    }
}
