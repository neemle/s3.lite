use crate::*;
use crate::prelude::*;
use crate::admin_types;
use s3lite_ctx::Ctx;

/// Builds the replicated form of an IAM item: the item as given, plus the revision facts a peer needs to order it.
pub struct ReplicationItemBuilder<'a> {
    ctx: &'a Ctx,
    store: Arc<IAMStoreSys>,
    item: &'a admin_types::SRIAMItem,
    out: IamReplicationItem,
}

impl<'a> ReplicationItemBuilder<'a> {
    pub fn new(ctx: &'a Ctx, store: Arc<IAMStoreSys>, item: &'a admin_types::SRIAMItem) -> Self {
        Self { ctx, store, item, out: IamReplicationItem { sriam_item: item.clone(), ..Default::default() } }
    }

    pub async fn build(mut self) -> (IamReplicationItem, Result<()>) {
        let result = self.annotate().await;
        (self.out, result)
    }

    async fn annotate(&mut self) -> Result<()> {
        self.annotate_sts_delete().await?;
        self.annotate_service_account().await?;
        self.annotate_group_snapshot().await?;
        self.annotate_group_boundary().await?;
        self.annotate_user().await
    }

    async fn annotate_sts_delete(&mut self) -> Result<()> {
        if self.item.type_ != IAM_STS_DELETE_TYPE {
            return Ok(());
        }
        let revision = load_iam_revision(self.ctx, self.store.iam_storage_api.as_ref(), &get_user_identity_path(&self.item.name, STS_USER)).await?;
        self.out.sts_expires_at = revision.expires_at.clone();
        Ok(())
    }

    async fn annotate_service_account(&mut self) -> Result<()> {
        let item = self.item;
        let Some(change) = item.svc_acc_change.as_ref().filter(|_| item.type_ == admin_types::SRIAM_ITEM_SVC_ACC) else {
            return Ok(());
        };
        let access_key = change.create.as_ref().map(|create| create.access_key.clone()).or_else(|| change.update.as_ref().map(|update| update.access_key.clone())).unwrap_or_default();
        if access_key.is_empty() {
            return Ok(());
        }
        // A create or an edit goes out as the account stored now: the
        // whole record, under its revision, whatever the caller's item
        // says. A peer orders items by revision and drops an older one,
        // so an edit sent as the fields it changed would lose every
        // earlier edit that did not reach the peer, or reaches it late.
        // A later write that won before sending goes out in place of
        // this one.
        let account = self.stored_service_account(&access_key).await?;
        let snapshot = service_account_snapshot(&self.store.auth, account.clone())?;
        self.out.svc_acc_change = Some(admin_types::SRSvcAccChange { create: Some(snapshot), ..Default::default() });
        self.out.updated_at = account.updated_at.clone();
        self.out.revoked_before = account.revoked_before.clone();
        Ok(())
    }

    async fn stored_service_account(&self, access_key: &str) -> Result<UserIdentity> {
        let storage = &self.store.iam_storage_api;
        let mut stored: HashMap<String, UserIdentity> = HashMap::with_capacity(1);
        if let Err(err) = storage.load_user(self.ctx, access_key, SVC_USER, &mut stored).await
            && !s3lite_errkit::has(&err, &IamError::NoSuchUser) {
                return Err(err);
            }
        if let Some(account) = stored.get(access_key) {
            return Ok(account.clone());
        }
        // Nothing is sent for an account that is deleted, expired or
        // of a revoked parent meanwhile; a deletion replicates itself.
        // A stored token that cannot be read is an error, and the
        // account is not taken for sent.
        let mut raw = UserIdentity::default();
        let mut outcome = storage.load_iam_config(self.ctx, &mut raw, &get_user_identity_path(access_key, SVC_USER)).await;
        if outcome.is_ok() && !raw.deleted && !raw.credentials.is_expired() {
            outcome = extract_jwt_claims(&self.store.auth, &raw).map(|_| ());
        }
        if let Err(err) = outcome
            && !s3lite_errkit::has(&err, &ConfigError::NotFound) {
                return Err(err);
            }
        Err(anyhow::Error::new(IamRevisionError::StaleUpdate))
    }

    async fn annotate_group_snapshot(&mut self) -> Result<()> {
        let item = self.item;
        let Some(group_item) = item.group_info.as_ref().filter(|group_item| item.type_ == admin_types::SRIAM_ITEM_GROUP_INFO && !group_item.update_req.is_remove) else {
            return Ok(());
        };
        self.out.group_snapshot = true;
        let group = &group_item.update_req.group;
        let mut record = GroupInfo::default();
        self.store.iam_storage_api.load_iam_config(self.ctx, &mut record, &get_group_info_path(group)).await?;
        // The matching persisted snapshot carries member grant times. If a
        // later write won before sending, propagate that whole newer state.
        if record.deleted {
            return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
        }
        self.out.updated_at = record.updated_at.clone();
        self.out.revoked_before = record.revoked_before.clone();
        let members = self.store.rlock().effective_group_members(&record);
        self.out.group_grants = members.iter().map(|member| (member.clone(), record.member_grants.get(member).cloned().unwrap_or_default())).collect();
        let update_req = admin_types::GroupAddRemove { group: group.clone(), status: admin_types::GroupStatus::from(record.status.clone()), members, ..Default::default() };
        self.out.group_info = Some(admin_types::SRGroupInfo { update_req, ..Default::default() });
        Ok(())
    }

    async fn annotate_group_boundary(&mut self) -> Result<()> {
        let item = self.item;
        let Some(group_item) = item.group_info.as_ref().filter(|group_item| item.type_ == admin_types::SRIAM_ITEM_GROUP_INFO && group_item.update_req.is_remove && group_item.update_req.members.is_empty()) else {
            return Ok(());
        };
        let group = &group_item.update_req.group;
        let revision = load_iam_revision(self.ctx, self.store.iam_storage_api.as_ref(), &get_group_info_path(group)).await?;
        if !revision.deleted && !revision.revoked_before.is_zero() {
            self.out.type_ = IAM_GROUP_BOUNDARY_TYPE.to_string();
            self.out.group_info = None;
            self.out.group_revocation = Some(IamGroupBoundary { group: group.clone(), before: revision.revoked_before.clone() });
            self.out.updated_at = revision.revoked_before.clone();
        }
        Ok(())
    }

    async fn annotate_user(&mut self) -> Result<()> {
        let item = self.item;
        let Some(user_item) = item.iam_user.as_ref().filter(|_| item.type_ == admin_types::SRIAM_ITEM_IAM_USER) else {
            return Ok(());
        };
        let revision = load_iam_revision(self.ctx, self.store.iam_storage_api.as_ref(), &get_user_identity_path(&user_item.access_key, REG_USER)).await?;
        if user_item.is_delete_req && !revision.deleted && !revision.revoked_before.is_zero() {
            self.out.type_ = IAM_USER_BOUNDARY_TYPE.to_string();
            self.out.iam_user = None;
            self.out.user_revocation = Some(IamUserBoundary { user: user_item.access_key.clone(), before: revision.revoked_before.clone() });
            self.out.updated_at = revision.revoked_before.clone();
        } else if !user_item.is_delete_req {
            if revision.deleted || revision.timestamp().is_after(&item.updated_at) {
                return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
            }
            self.out.revoked_before = revision.revoked_before.clone();
        }
        Ok(())
    }
}
