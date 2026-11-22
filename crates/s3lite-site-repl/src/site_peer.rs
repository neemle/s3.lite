//! What a site does when a peer calls it (the server side of the site-to-site RPC): dispatch of the replicated IAM items,
//! bucket metadata and bucket operations to the site replication system, the IAM revision protocol, and the check of the
//! account a call is made as.
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_ports::cmd::DeleteBucketOptions;
use s3lite_types::reloc::api_errors::ERR_NONE;
use anyhow::Error;
use crate::IAM_REVISION_PROTOCOL;
use s3lite_service_core::cmd::IamRevisionBatch;
use crate::MAX_IAM_REVISION_BATCH;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_service_core::cmd::ReqHead;
use s3lite_types::domain::types::RequestError;
use anyhow::Result;
use crate::SiteReplicationSys;
use s3lite_erasure::cmd::TIME_SENTINEL;
use anyhow::anyhow;
use crate::apply_iam_replication_item;
use crate::err_sr_invalid_request;
use s3lite_service_core::cmd::get_condition_values;
use crate::get_sr_bucket_delete_op;
use s3lite_service_core::cmd::parse_bucket_policy_strict_bytes;
use s3lite_service_core::cmd::parse_bucket_quota;
use s3lite_bucket_meta::parse_policy_snapshot_bytes;
use s3lite_request_auth::sigv4_verify;
use crate::time_from_pb;
use s3lite_admin_types as admin_types;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;

fn invalid_request() -> Error {
    err_sr_invalid_request(anyhow::Error::new(RequestError::InvalidArgument))
}

/// The secret key of the account `access_key` when the account is valid and its policy allows the admin action `action`
/// (what the admin API checks after the signature of a request); None otherwise.
pub async fn site_caller_secret(app: &'static AppState, access_key: &str, action: policy::AdminAction) -> Option<String> {
    let auth = AuthCtx::of(app);
    let head = ReqHead::new(&::http::Method::POST, &::http::Uri::from_static("/"), &::http::HeaderMap::new(), "", false);
    let (credentials, owner, error) = sigv4_verify::check_key_valid(&auth, &Ctx::background(), "", access_key).await;
    if error != ERR_NONE {
        return None;
    }
    let allowed = auth
        .iam
        .iam_sys
        .is_allowed(policy::Args {
            account_name: credentials.access_key.clone(),
            groups: credentials.groups.clone(),
            action: policy::Action::from(action),
            condition_values: get_condition_values(auth.iam, &head, "", &credentials),
            is_owner: owner,
            claims: credentials.claims.clone(),
            ..Default::default()
        })
        .await;
    allowed.then_some(credentials.secret_key)
}

/// The IAM revision protocol of a peer's call: applies the batch (a JSON `iamRevisionBatch`, none for a status request) and
/// answers with the status of this site's IAM revisions and the failures of the items.
pub async fn peer_iam_revisions(app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<pb::IamRevisionsReply> {
    let mut failures: Vec<String> = Vec::new();
    if !batch_json.is_empty() {
        let batch: IamRevisionBatch = serde_json::from_slice(batch_json).map_err(err_sr_invalid_request)?;
        if batch.version != IAM_REVISION_PROTOCOL || batch.items.is_empty() || batch.items.len() > MAX_IAM_REVISION_BATCH {
            return Err(invalid_request());
        }
        for (i, item) in batch.items.into_iter().enumerate() {
            let ty = item.type_.clone();
            if let Err(error) = apply_iam_replication_item(&AuthCtx::of(app), ctx, item).await {
                failures.push(format!("item {i} ({ty}): {error}"));
            }
        }
    }
    let store = app.iam.iam_sys.read().as_ref().map(|sys| sys.store()).ok_or_else(|| anyhow!("IAM is not initialized"))?;
    let status = store.iam_revision_status();
    Ok(pb::IamRevisionsReply { version: status.version, node: status.node, instance: status.instance, digest: status.digest, errors: failures })
}

impl SiteReplicationSys {
    /// Applies an IAM item replicated by a peer.
    pub async fn peer_replicate_iam_item(&self, item: admin_types::SRIAMItem) -> Result<()> {
        let at = item.updated_at;
        match item.type_.as_str() {
            admin_types::SRIAM_ITEM_POLICY => self.peer_policy_item(&item).await,
            admin_types::SRIAM_ITEM_SVC_ACC => self.peer_svc_acc_change_handler(item.svc_acc_change, at).await,
            admin_types::SRIAM_ITEM_POLICY_MAPPING => self.peer_policy_mapping_handler(item.policy_mapping, at).await,
            admin_types::SRIAM_ITEM_STS_ACC => self.peer_sts_acc_handler(item.sts_credential, at).await,
            admin_types::SRIAM_ITEM_IAM_USER => self.peer_iam_user_change_handler(item.iam_user, at).await,
            admin_types::SRIAM_ITEM_GROUP_INFO => self.peer_group_info_change_handler(item.group_info, at).await,
            _ => Err(invalid_request()),
        }
    }

    async fn peer_policy_item(&self, item: &admin_types::SRIAMItem) -> Result<()> {
        let policy = match item.policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(parse_policy_snapshot_bytes(raw)?).filter(|p| !p.is_blank()),
        };
        self.peer_add_policy_handler(&item.name, policy, item.updated_at).await
    }

    /// Applies a bucket metadata change replicated by a peer.
    pub async fn peer_replicate_bucket_item(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        if item.bucket.is_empty() {
            return Err(invalid_request());
        }
        match item.type_.as_str() {
            admin_types::SR_BUCKET_META_TYPE_POLICY => self.peer_bucket_policy_item(&item).await,
            admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG => self.peer_bucket_quota_item(&item).await,
            admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG => self.peer_bucket_object_lock_config_item(&item).await,
            _ => self.peer_bucket_config_item(item).await,
        }
    }

    /// The bucket configurations that are documents of their own (versioning, tags, SSE, CORS, expiry rules), and the other
    /// metadata changes.
    async fn peer_bucket_config_item(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        let (bucket, at) = (item.bucket.as_str(), item.updated_at);
        match item.type_.as_str() {
            admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG => self.peer_bucket_versioning_handler(bucket, item.versioning.clone(), at).await,
            admin_types::SR_BUCKET_META_TYPE_TAGS => self.peer_bucket_tagging_handler(bucket, item.tags.clone(), at).await,
            admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG => self.peer_bucket_sse_config_handler(bucket, item.sse_config.clone(), at).await,
            admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG => self.peer_bucket_cors_config_handler(bucket, item.cors.clone(), at).await,
            admin_types::SR_BUCKET_META_LC_CONFIG => self.peer_bucket_lc_config_handler(bucket, item.expiry_lc_config.clone(), at).await,
            _ => self.peer_bucket_metadata_update_handler(item.clone()).await,
        }
    }

    async fn peer_bucket_policy_item(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        let policy = match item.policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(parse_bucket_policy_strict_bytes(raw, &item.bucket)?).filter(|p| !p.is_blank()),
        };
        self.peer_bucket_policy_handler(&item.bucket, policy, item.updated_at).await
    }

    async fn peer_bucket_quota_item(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        let quota = if item.quota.is_empty() { None } else { Some(parse_bucket_quota(&item.bucket, &item.quota)?) };
        self.peer_bucket_quota_config_handler(&item.bucket, quota, item.updated_at).await
    }

    /// A bucket operation a peer asks for: make with versioning, configure replication, delete, purge.
    pub async fn peer_bucket_op(&self, object_api: &Arc<dyn ObjectLayer>, request: &pb::BucketOpRequest) -> Result<()> {
        let bucket = request.bucket.as_str();
        let op = admin_types::BktOp::from(request.operation.clone());
        if op == admin_types::MAKE_WITH_VERSIONING_BKT_OP {
            let created = request.created_at.clone().map_or_else(|| TIME_SENTINEL.clone(), |t| time_from_pb(Some(t)));
            let options = MakeBucketOptions { lock_enabled: request.lock_enabled, versioning_enabled: request.versioning_enabled, force_create: request.force_create, created_at: created, ..Default::default() };
            self.peer_bucket_make_with_versioning_handler(bucket, options).await
        } else if op == admin_types::CONFIGURE_REPL_BKT_OP {
            self.peer_bucket_configure_repl_handler(self.deps().repl, bucket).await
        } else if op == admin_types::DELETE_BUCKET_BKT_OP || op == admin_types::FORCE_DELETE_BUCKET_BKT_OP {
            let options = DeleteBucketOptions { force: op == admin_types::FORCE_DELETE_BUCKET_BKT_OP, sr_delete_op: get_sr_bucket_delete_op(true), ..Default::default() };
            self.peer_bucket_delete_handler(bucket, options).await
        } else if op == admin_types::PURGE_DELETED_BUCKET_OP {
            self.purge_deleted_bucket(object_api, bucket).await;
            Ok(())
        } else {
            Err(invalid_request())
        }
    }
}
