//! The bucket quota and the remote replication targets of a bucket: `/api/v1/buckets/{bucket}/quota` and
//! `/api/v1/buckets/{bucket}/replication-targets`.
use super::super::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::cmd::bucket;
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_config::internal::config;
use s3lite_kernel::domain::kernel::objnames::path_clean;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    ActiveWorkerStatUpdate, AuthPorts, BUCKET_QUOTA_CONFIG_FILE, BUCKET_TARGETS_FILE,
    BucketConfigRules, BucketConfigUpdates, BucketReplicationSources, ErrorCodeMapExt,
    HealingTrackerPersist, RemoteTargetAdministration, RemoteTargetCatalog,
    ReplicationStatsUpdates, SiteReplicationHooks, SiteReplicationState, SrDepsPorts, TierLookup,
    parse_bucket_quota, repl_log_if, site_replication, target, to_api_error,
};
use s3lite_types::cmd::RemoteTargetConnectionErr;
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_ADMIN_CONFIG_BAD_JSON, ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE,
    ERR_REMOTE_TARGET_DENY_ADD_ERROR, ERR_REMOTE_TARGET_NOT_FOUND_ERROR,
    ERR_REPLICATION_BANDWIDTH_LIMIT_ERROR, ERR_REPLICATION_REMOTE_CONNECTION_ERROR,
};
use s3lite_types::reloc::hostnet::is_local_host;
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
use crate::admin_types;
use crate::pkg::policy;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

/// The largest body of a quota or remote target document.
const MAX_TARGET_BODY_SIZE: usize = 1 << 20;

/// The query of the request as values (the update operations of a remote target are query keys).
pub fn query_values(call: &AdminCall) -> s3lite_urlkit::Values {
    s3lite_urlkit::parse_query_partial(call.request.uri.query().unwrap_or("")).0
}

/// Overlays the operation `op` of an update of a remote target on the stored target `stored`.
pub fn apply_target_update(stored: &mut admin_types::BucketTarget, update: &admin_types::BucketTarget, op: admin_types::TargetUpdateType, site_replication: bool) {
    match op {
        // credentials are updated in bucket replication only: the site replicator credentials are never shown
        admin_types::CREDENTIALS_UPDATE_TYPE if !site_replication => {
            stored.credentials = update.credentials.clone();
            stored.target_bucket = update.target_bucket.clone();
            stored.secure = update.secure;
            stored.endpoint = update.endpoint.clone();
        }
        admin_types::SYNC_UPDATE_TYPE => stored.replication_sync = update.replication_sync,
        admin_types::PROXY_UPDATE_TYPE => stored.disable_proxy = update.disable_proxy,
        admin_types::PATH_UPDATE_TYPE => stored.path = update.path.clone(),
        admin_types::BANDWIDTH_LIMIT_UPDATE_TYPE => stored.bandwidth_limit = update.bandwidth_limit,
        admin_types::HEALTH_CHECK_DURATION_UPDATE_TYPE => stored.health_check_duration = update.health_check_duration,
        _ => {}
    }
}

impl AdminAPIHandlers {
    /// Fails with the error of the object layer when the bucket does not exist.
    pub(super) async fn existing_bucket(&self, call: &AdminCall, object_api: &Arc<dyn ObjectLayer>, bucket: &str) -> std::result::Result<(), AdminErr> {
        match object_api.get_bucket_info(&call.ctx, bucket, BucketOptions::default()).await {
            Ok(_) => Ok(()),
            Err(error) => Err(call.fail_api(to_api_error(&call.ctx, error))),
        }
    }

    // PutBucketQuotaConfigHandler - PUT /api/v1/buckets/{bucket}/quota
    // Places a quota configuration on the bucket: the quota is applied by default to enforce the total quota of the bucket.
    pub(crate) async fn put_bucket_quota_config_handler(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::SET_BUCKET_QUOTA_ADMIN_ACTION).await?;
        let bucket = path_clean(&call.form("bucket"));
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let data = call.body(MAX_TARGET_BODY_SIZE).await?.to_vec();
        parse_bucket_quota(&bucket, &data).map_err(|error| call.fail_api(to_api_error(&call.ctx, error)))?;
        let updated_at = self.app.buckets.bucket_metadata_sys.update(&call.ctx, &bucket, BUCKET_QUOTA_CONFIG_FILE, data.clone()).await.map_err(|error| call.fail_api(to_api_error(&call.ctx, error)))?;
        let bucket_meta = admin_types::SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG.into(), bucket: bucket, quota: data, updated_at: updated_at, ..Default::default() };
        repl_log_if(&call.ctx, self.app.repl.site_replication_sys.bucket_meta_hook(bucket_meta).await.err(), &[]);
        call.ok()
    }

    // GetBucketQuotaConfigHandler - GET /api/v1/buckets/{bucket}/quota
    pub async fn get_bucket_quota_config_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::GET_BUCKET_QUOTA_ADMIN_ACTION).await?;
        let bucket = path_clean(&call.form("bucket"));
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let (config, _) = self.app.buckets.bucket_metadata_sys.get_quota_config(&call.ctx, &bucket).await.map_err(|error| call.fail_err(&error))?;
        call.ok_json(&config)
    }

    // SetRemoteTargetHandler - PUT /api/v1/buckets/{bucket}/replication-targets: sets (or with `update=true` updates) a
    // remote target of the bucket and answers its ARN.
    pub(crate) async fn set_remote_target_handler(&self, mut call: AdminCall) -> AdminResult {
        let bucket = path_clean(&call.form("bucket"));
        let update = call.form("update") == "true";
        let (object_api, _) = call.auth(policy::SET_BUCKET_TARGET_ACTION).await?;
        self.existing_bucket(&call, &object_api, &bucket).await?;
        let mut target = self.parse_remote_target(&mut call, &bucket).await?;
        if !update {
            let exists: bool; // true if the ARN exists already
            (target.arn, exists) = self.app.repl.bucket_target_sys.get_remote_arn(&bucket, Some(&target), "");
            if exists {
                return call.ok_json(&serde_json::json!({ "arn": target.arn })); // the pre-existing ARN
            }
        }
        if target.arn.is_empty() {
            return Err(call.fail(ERR_ADMIN_CONFIG_BAD_JSON));
        }
        if self.app.repl.site_replication_sys.is_enabled() && !update {
            return Err(call.fail(ERR_REMOTE_TARGET_DENY_ADD_ERROR));
        }
        if update {
            target = self.updated_remote_target(&call, &bucket, &target)?;
        }
        self.store_remote_target(&call, &bucket, update, target).await
    }

    /// The remote target of the request body, for the bucket.
    async fn parse_remote_target(&self, call: &mut AdminCall, bucket: &str) -> std::result::Result<admin_types::BucketTarget, AdminErr> {
        let body = call.body(MAX_TARGET_BODY_SIZE).await?;
        let mut target: admin_types::BucketTarget = serde_json::from_slice(&body).map_err(|err| call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_ADMIN_CONFIG_BAD_JSON, Some(&Error::from(err)))))?;
        let same_target = is_local_host(&target.url().hostname(), &target.url().port(), &self.host.node.srv_port()).unwrap_or(false);
        if same_target && bucket == target.target_bucket {
            return Err(call.fail(ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE));
        }
        target.source_bucket = bucket.to_string();
        Ok(target)
    }

    /// The stored remote target with the updates of the request (the operations named in the query) overlaid.
    fn updated_remote_target(&self, call: &AdminCall, bucket: &str, update: &admin_types::BucketTarget) -> std::result::Result<admin_types::BucketTarget, AdminErr> {
        let mut stored = self.app.repl.bucket_target_sys.get_remote_bucket_target_by_arn(&call.ctx, bucket, &update.arn);
        if stored.empty() {
            return Err(call.fail(ERR_REMOTE_TARGET_NOT_FOUND_ERROR));
        }
        let site_replication = self.app.repl.site_replication_sys.is_enabled();
        for op in admin_types::get_target_update_ops(&query_values(call)) {
            apply_target_update(&mut stored, update, op, site_replication);
        }
        Ok(stored)
    }

    /// Sets the target, saves the targets of the bucket and answers the ARN.
    async fn store_remote_target(&self, call: &AdminCall, bucket: &str, update: bool, target: admin_types::BucketTarget) -> AdminResult {
        // enforce minimum bandwidth limit as 100MBps
        if target.bandwidth_limit > 0 && target.bandwidth_limit < 100 * 1000 * 1000 {
            return Err(call.fail(ERR_REPLICATION_BANDWIDTH_LIMIT_ERROR));
        }
        if let Err(error) = self.app.repl.bucket_target_sys.set_target(&call.ctx, bucket, &target, update).await {
            let api_err = if s3lite_errkit::find::<_, RemoteTargetConnectionErr>(&error).is_some() {
                ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_REMOTE_CONNECTION_ERROR, Some(&error))
            } else {
                to_api_error(&call.ctx, error)
            };
            return Err(call.fail_api(api_err));
        }
        self.save_bucket_targets(call, bucket).await?;
        call.ok_json(&serde_json::json!({ "arn": target.arn }))
    }

    /// Saves the targets of the bucket in its metadata.
    pub(super) async fn save_bucket_targets(&self, call: &AdminCall, bucket: &str) -> std::result::Result<(), AdminErr> {
        let targets = self.app.repl.bucket_target_sys.list_bucket_targets(&call.ctx, bucket).map_err(|err| call.fail_api(to_api_error(&call.ctx, err)))?;
        let tgt_bytes = serde_json::to_vec(&targets).map_err(|err| call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_ADMIN_CONFIG_BAD_JSON, Some(&Error::from(err)))))?;
        self.app.buckets.bucket_metadata_sys.update(&call.ctx, bucket, BUCKET_TARGETS_FILE, tgt_bytes).await.map_err(|err| call.fail_api(to_api_error(&call.ctx, err)))?;
        Ok(())
    }

    // ListRemoteTargetsHandler - GET /api/v1/buckets/{bucket}/replication-targets: the remote targets of the bucket, or with
    // `type` only those of that ARN type.
    pub(crate) async fn list_remote_targets_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::GET_BUCKET_TARGET_ACTION).await?;
        let bucket = path_clean(&call.form("bucket"));
        self.existing_bucket(&call, &object_api, &bucket).await?;
        self.app.buckets.bucket_metadata_sys.get_bucket_targets_config(&bucket).await.map_err(|error| call.fail_err(&error))?;
        let targets = self.app.repl.bucket_target_sys.list_targets(&call.ctx, &bucket, &call.form("type"));
        if targets.is_empty() {
            return call.ok_bytes(b"null".to_vec()); // no targets: null, as before
        }
        call.ok_json(&targets)
    }

    // RemoveRemoteTargetHandler - DELETE /api/v1/buckets/{bucket}/replication-targets?arn=: removes the target with the ARN.
    pub(crate) async fn remove_remote_target_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::SET_BUCKET_TARGET_ACTION).await?;
        let bucket = path_clean(&call.form("bucket"));
        self.existing_bucket(&call, &object_api, &bucket).await?;
        self.app.repl.bucket_target_sys.remove_target(&call.ctx, &bucket, &call.form("arn")).await.map_err(|error| call.fail_api(to_api_error(&call.ctx, error)))?;
        self.save_bucket_targets(&call, &bucket).await?;
        call.ok()
    }
}
