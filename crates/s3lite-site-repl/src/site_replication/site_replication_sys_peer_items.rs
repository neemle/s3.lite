use crate::prelude::Result;
use crate::{
    DeleteBucketOptions, MakeBucketOptions, ObjectLayer, TIME_SENTINEL, admin_types,
    get_sr_bucket_delete_op, invalid_request, parse_bucket_policy_strict_bytes,
    parse_bucket_quota, parse_policy_snapshot_bytes, time_from_pb,
};
use std::sync::Arc;
use crate::site_replication::SiteReplicationSys;
use s3lite_sitepb::pb;
use s3lite_types::reloc::iam::whole_built_in;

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

pub(super) async fn peer_policy_item(&self, item: &admin_types::SRIAMItem) -> Result<()> {
        let policy = match item.policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(whole_built_in(&item.name, parse_policy_snapshot_bytes(raw)?)).filter(|p| !p.is_blank()),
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
    pub(super) async fn peer_bucket_config_item(&self, item: admin_types::SRBucketMeta) -> Result<()> {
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

pub(super) async fn peer_bucket_policy_item(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        let policy = match item.policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(parse_bucket_policy_strict_bytes(raw, &item.bucket)?).filter(|p| !p.is_blank()),
        };
        self.peer_bucket_policy_handler(&item.bucket, policy, item.updated_at).await
    }

pub(super) async fn peer_bucket_quota_item(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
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
