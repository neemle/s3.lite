//! What a site does when a peer calls it (the server side of the site-to-site RPC): dispatch of the replicated IAM items,
//! bucket metadata and bucket operations to the site replication system, the IAM revision protocol, and the check of the
//! account a call is made as.
use super::*;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;

fn invalid_request() -> Error {
    errSRInvalidRequest(anyhow::Error::new(RequestError::InvalidArgument))
}

/// The secret key of the account `access_key` when the account is valid and its policy allows the admin action `action`
/// (what the admin API checks after the signature of a request); None otherwise.
pub async fn siteCallerSecret(app: &'static AppState, access_key: &str, action: policy::AdminAction) -> Option<String> {
    let auth = AuthCtx::of(app);
    let head = ReqHead::new(&::http::Method::POST, &::http::Uri::from_static("/"), &::http::HeaderMap::new(), "", false);
    let (cred, owner, err) = sigv4_verify::check_key_valid(&auth, &Ctx::background(), "", access_key).await;
    if err != ErrNone {
        return None;
    }
    let allowed = auth
        .iam
        .iam_sys
        .IsAllowed(policy::Args {
            AccountName: cred.AccessKey.clone(),
            Groups: cred.Groups.clone(),
            Action: policy::Action::from(action),
            ConditionValues: getConditionValues(auth.iam, &head, "", &cred),
            IsOwner: owner,
            Claims: cred.Claims.clone(),
            ..Default::default()
        })
        .await;
    allowed.then_some(cred.SecretKey)
}

/// The IAM revision protocol of a peer's call: applies the batch (a JSON `iamRevisionBatch`, none for a status request) and
/// answers with the status of this site's IAM revisions and the failures of the items.
pub async fn peerIAMRevisions(app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<pb::IamRevisionsReply> {
    let mut failures: Vec<String> = Vec::new();
    if !batch_json.is_empty() {
        let batch: iamRevisionBatch = serde_json::from_slice(batch_json).map_err(errSRInvalidRequest)?;
        if batch.Version != iamRevisionProtocol || batch.Items.is_empty() || batch.Items.len() > maxIAMRevisionBatch {
            return Err(invalid_request());
        }
        for (i, item) in batch.Items.into_iter().enumerate() {
            let ty = item.Type.clone();
            if let Err(err) = applyIAMReplicationItem(&AuthCtx::of(app), ctx, item).await {
                failures.push(format!("item {i} ({ty}): {err}"));
            }
        }
    }
    let store = app.iam.iam_sys.read().as_ref().map(|sys| sys.store()).ok_or_else(|| anyhow!("IAM is not initialized"))?;
    let status = store.iamRevisionStatus();
    Ok(pb::IamRevisionsReply { version: status.Version, node: status.Node, instance: status.Instance, digest: status.Digest, errors: failures })
}

impl SiteReplicationSys {
    /// Applies an IAM item replicated by a peer.
    pub async fn peerReplicateIAMItem(&self, item: admin_types::SRIAMItem) -> Result<()> {
        let at = item.UpdatedAt;
        match item.Type.as_str() {
            admin_types::SRIAMItemPolicy => self.peerPolicyItem(&item).await,
            admin_types::SRIAMItemSvcAcc => self.PeerSvcAccChangeHandler(item.SvcAccChange, at).await,
            admin_types::SRIAMItemPolicyMapping => self.PeerPolicyMappingHandler(item.PolicyMapping, at).await,
            admin_types::SRIAMItemSTSAcc => self.PeerSTSAccHandler(item.STSCredential, at).await,
            admin_types::SRIAMItemIAMUser => self.PeerIAMUserChangeHandler(item.IAMUser, at).await,
            admin_types::SRIAMItemGroupInfo => self.PeerGroupInfoChangeHandler(item.GroupInfo, at).await,
            _ => Err(invalid_request()),
        }
    }

    async fn peerPolicyItem(&self, item: &admin_types::SRIAMItem) -> Result<()> {
        let policy = match item.Policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(parsePolicySnapshotBytes(raw)?).filter(|p| !p.IsEmpty()),
        };
        self.PeerAddPolicyHandler(&item.Name, policy, item.UpdatedAt).await
    }

    /// Applies a bucket metadata change replicated by a peer.
    pub async fn peerReplicateBucketItem(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        if item.Bucket.is_empty() {
            return Err(invalid_request());
        }
        match item.Type.as_str() {
            admin_types::SRBucketMetaTypePolicy => self.peerBucketPolicyItem(&item).await,
            admin_types::SRBucketMetaTypeQuotaConfig => self.peerBucketQuotaItem(&item).await,
            admin_types::SRBucketMetaTypeObjectLockConfig => self.peerBucketObjectLockConfigItem(&item).await,
            _ => self.peerBucketConfigItem(item).await,
        }
    }

    /// The bucket configurations that are documents of their own (versioning, tags, SSE, CORS, expiry rules), and the other
    /// metadata changes.
    async fn peerBucketConfigItem(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        let (bucket, at) = (item.Bucket.as_str(), item.UpdatedAt);
        match item.Type.as_str() {
            admin_types::SRBucketMetaTypeVersionConfig => self.PeerBucketVersioningHandler(bucket, item.Versioning.clone(), at).await,
            admin_types::SRBucketMetaTypeTags => self.PeerBucketTaggingHandler(bucket, item.Tags.clone(), at).await,
            admin_types::SRBucketMetaTypeSSEConfig => self.PeerBucketSSEConfigHandler(bucket, item.SSEConfig.clone(), at).await,
            admin_types::SRBucketMetaTypeCorsConfig => self.PeerBucketCorsConfigHandler(bucket, item.Cors.clone(), at).await,
            admin_types::SRBucketMetaLCConfig => self.PeerBucketLCConfigHandler(bucket, item.ExpiryLCConfig.clone(), at).await,
            _ => self.PeerBucketMetadataUpdateHandler(item.clone()).await,
        }
    }

    async fn peerBucketPolicyItem(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        let policy = match item.Policy.trim_ascii() {
            b"" | b"null" => None,
            raw => Some(parseBucketPolicyStrictBytes(raw, &item.Bucket)?).filter(|p| !p.IsEmpty()),
        };
        self.PeerBucketPolicyHandler(&item.Bucket, policy, item.UpdatedAt).await
    }

    async fn peerBucketQuotaItem(&self, item: &admin_types::SRBucketMeta) -> Result<()> {
        let quota = if item.Quota.is_empty() { None } else { Some(parseBucketQuota(&item.Bucket, &item.Quota)?) };
        self.PeerBucketQuotaConfigHandler(&item.Bucket, quota, item.UpdatedAt).await
    }

    /// A bucket operation a peer asks for: make with versioning, configure replication, delete, purge.
    pub async fn peerBucketOp(&self, objectAPI: &Arc<dyn ObjectLayer>, req: &pb::BucketOpRequest) -> Result<()> {
        let bucket = req.bucket.as_str();
        let op = admin_types::BktOp::from(req.operation.clone());
        if op == admin_types::MakeWithVersioningBktOp {
            let created = req.created_at.clone().map_or_else(|| timeSentinel.clone(), |t| timeFromPb(Some(t)));
            let opts = MakeBucketOptions { LockEnabled: req.lock_enabled, VersioningEnabled: req.versioning_enabled, ForceCreate: req.force_create, CreatedAt: created, ..Default::default() };
            self.PeerBucketMakeWithVersioningHandler(bucket, opts).await
        } else if op == admin_types::ConfigureReplBktOp {
            self.PeerBucketConfigureReplHandler(self.deps().repl, bucket).await
        } else if op == admin_types::DeleteBucketBktOp || op == admin_types::ForceDeleteBucketBktOp {
            let opts = DeleteBucketOptions { Force: op == admin_types::ForceDeleteBucketBktOp, SRDeleteOp: getSRBucketDeleteOp(true), ..Default::default() };
            self.PeerBucketDeleteHandler(bucket, opts).await
        } else if op == admin_types::PurgeDeletedBucketOp {
            self.purgeDeletedBucket(objectAPI, bucket).await;
            Ok(())
        } else {
            Err(invalid_request())
        }
    }
}
