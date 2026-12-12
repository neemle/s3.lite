use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use std::any::Any;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::IamRevision;
use s3lite_ports::cmd::iam_cache::iam_replication_time;
use sha2::{Digest, Sha256};
use crate::iam_revision::iam_user_revocation::IamUserRevocation;
use crate::iam_revision::iam_group_revocation::IamGroupRevocation;
use crate::iam_revision::iam_expire_identity::IamExpireIdentity;
use crate::iam_revision::iam_identity_edit::IamIdentityEdit;
use crate::iam_revision::iam_identity_create::IamIdentityCreate;
use crate::iam_revision::iam_deletion::with_iam_replication_time;
use crate::iam_revision::iam_expiration::expire_iamsts_config;
use crate::iam_revision::iam_revision_error::IamRevisionError;
use crate::iam_revision::prepared::Prepared;
use crate::iam_revision::ordered::Ordered;

// One revision-checked write of an IAM record: the record is ordered against the revision stored now, under the
// distributed lock of its path, then stored.
pub(super) struct RevisionWrite<'a> {
    pub(super) auth: &'a AuthCtx<'a>,
    pub(super) store: &'a dyn IAMStorageAPI,
    pub(super) ctx: Ctx,
    pub(super) path: &'a str,
    pub(super) opts: Vec<Options>,
    pub(super) previous: IamRevision,
    // A revocation of an older event than the stored record only advances the boundary of the record it keeps.
    pub(super) retained: bool,
}

impl RevisionWrite<'_> {
    // Serialize compare-and-write across nodes, as well as tasks. Use a separate lock name so
    // saving the config does not reacquire this lock.
    pub(super) async fn lock_revision(&mut self) -> Result<Option<Box<dyn Any + Send>>> {
        if let Some(object_store) = self.store.as_any().downcast_ref::<IAMObjectStore>() {
            let api = object_store.obj_api.as_ref().unwrap();
            let lock = api.new_ns_lock(api.sys_dirs().meta(), &[&(self.path.to_string() + ".revision-lock")]);
            let acquired = lock.get_lock(&self.ctx, &self.auth.infra.operation_timeout).await?;
            let lock_to_release = lock.clone();
            let acquired_to_release = acquired.clone();
            let guard = scopeguard::guard((), move |_| {
                lock_to_release.unlock_exclusive(acquired_to_release);
            });
            self.ctx = acquired.context();
            return Ok(Some(Box::new(guard)));
        }
        if let Some(etcd_store) = self.store.as_any().downcast_ref::<IAMEtcdStore>() {
            // The lock is held by a lease that is kept alive until the guard drops; dropping revokes the lease, also when the
            // operation was canceled (the revoke runs on its own, bounded by a timeout, and lets the lease expire if etcd is
            // unreachable).
            let digest = Sha256::digest(self.path.as_bytes());
            let name = format!("{}/iam-revision-locks/{}", SYS_CONFIG_PREFIX, hex::encode(digest));
            let lock = tokio::select! {
                lock = etcd_store.client.lock(&name, 60) => lock?,
                _ = self.ctx.cancelled() => return Err(Error::from(self.ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))),
            };
            return Ok(Some(Box::new(lock)));
        }
        Ok(None)
    }

    pub(super) async fn save(&mut self, item: &mut (dyn Any + Send + Sync)) -> Result<()> {
        // Owned storage of the tombstone an expiry writes (the reference re-points `item` at a
        // fresh record).
        let mut expiry_record = UserIdentity { version: 1, deleted: true, ..Default::default() };
        let record = match self.prepare(item, &mut expiry_record).await? {
            Prepared::Record(record) => record,
            Prepared::Finished => return Ok(()),
        };
        let mut facts = self.read_facts(record).await?;
        self.check_sts_ordering(facts.deleted)?;
        if let Ordered::Finished = self.order_against_previous(record, &mut facts).await? {
            if facts.deleted {
                self.finish_removal().await?;
            }
            return Ok(());
        }
        self.complete_record(record, &mut facts).await?;
        self.store.save_iam_config(&self.ctx, record, self.path, std::mem::take(&mut self.opts)).await?;
        if self.retained {
            return Err(anyhow::Error::new(IamRevisionError::RevocationRetained));
        }
        Ok(())
    }

    // Where the store is shared with the original server, a removal that is already recorded may still have its record.
    pub(super) async fn finish_removal(&self) -> Result<()> {
        if let Some(object_store) = self.store.as_any().downcast_ref::<IAMObjectStore>() {
            return object_store.finish_kept_removal(&self.ctx, self.path).await;
        }
        match self.store.as_any().downcast_ref::<IAMEtcdStore>() {
            Some(etcd_store) => etcd_store.finish_kept_removal(&self.ctx, self.path).await,
            None => Ok(()),
        }
    }

    // Unwraps the operation the caller asked for into the record to store.
    pub(super) async fn prepare<'record>(&mut self, item: &'record mut (dyn Any + Send + Sync), expiry_record: &'record mut UserIdentity) -> Result<Prepared<'record>> {
        if item.is::<IamIdentityCreate>() {
            let operation = item.downcast_mut::<IamIdentityCreate>().unwrap();
            self.check_create_is_new().await?;
            return Ok(Prepared::Record(&mut operation.user_identity));
        }
        if item.is::<IamIdentityEdit>() {
            let operation = item.downcast_mut::<IamIdentityEdit>().unwrap();
            return self.prepare_edit(operation).await;
        }
        if item.is::<IamExpireIdentity>() {
            return self.prepare_expiry(expiry_record).await;
        }
        if item.is::<IamUserRevocation>() {
            let operation = item.downcast_mut::<IamUserRevocation>().unwrap();
            return Ok(Prepared::Record(self.prepare_user_revocation(operation)?));
        }
        if item.is::<IamGroupRevocation>() {
            let operation = item.downcast_mut::<IamGroupRevocation>().unwrap();
            return Ok(Prepared::Record(self.prepare_group_revocation(operation).await?));
        }
        Ok(Prepared::Record(item))
    }

    // A local create may recreate a deleted access key, but never replace a live stored record.
    pub(super) async fn check_create_is_new(&self) -> Result<()> {
        let (_, replicated) = iam_replication_time(&self.ctx);
        if replicated {
            return Ok(());
        }
        let mut current = UserIdentity::default();
        match self.store.load_iam_config(&self.ctx, &mut current, self.path).await {
            Ok(()) if !current.deleted => Err(anyhow!("{}: access key already exists in storage", IamError::IAMServiceAccountNotAllowed.to_string())),
            // A tombstone or an absent record can be recreated. The
            // existing revision path below retains its revocation boundary.
            Ok(()) => Ok(()),
            Err(err) if s3lite_errkit::has(&err, &ConfigError::NotFound) => Ok(()),
            Err(err) => Err(err),
        }
    }

    pub(super) async fn prepare_edit<'record>(&mut self, operation: &'record mut IamIdentityEdit) -> Result<Prepared<'record>> {
        let mut current = self.stored_identity_for_edit().await?;
        // Normalize the record as the identity loaders do: the path names the
        // access key, the claims are the token's, and a deprecated comment
        // stands in for an empty description.
        if current.credentials.access_key.is_empty() {
            current.credentials.access_key = operation.access_key.clone();
        }
        if !current.credentials.session_token.is_empty() {
            let claims = extract_jwt_claims(self.auth, &current)?;
            current.credentials.claims = claims.map().into_iter().collect();
        }
        if current.credentials.description.is_empty() {
            current.credentials.description = current.credentials.comment.clone();
        }
        if let Err(err) = (operation.edit)(&mut current) {
            if s3lite_errkit::has(&err, &IamRevisionError::IdentityUnchanged) {
                operation.user_identity = current;
                operation.unchanged = true;
                return Ok(Prepared::Finished);
            }
            return Err(err);
        }
        current.updated_at = Timestamp::default(); // a new revision, as for any local edit
        operation.user_identity = current.clone();
        if self.path.starts_with(IAM_CONFIG_STS_PREFIX) {
            // Keep the record expiring with its token, as SetTempUser stores it.
            self.opts = vec![Options { ttl: std::cmp::max(1, current.credentials.expiration.until_now().as_secs_f64() as i64) }];
        }
        Ok(Prepared::Record(&mut operation.user_identity))
    }

    // The record an edit applies to; an identity that is absent or deleted is refused.
    pub(super) async fn stored_identity_for_edit(&self) -> Result<UserIdentity> {
        let mut current = UserIdentity::default();
        let loaded = self.store.load_iam_config(&self.ctx, &mut current, self.path).await;
        if let Err(err) = &loaded
            && s3lite_errkit::has(err, &ConfigError::NotFound) {
                return Err(anyhow::Error::new(IamRevisionError::IdentityGone));
            }
        loaded?;
        if current.deleted {
            let (origin, replicated) = iam_replication_time(&self.ctx);
            if replicated && !origin.is_after(&self.previous.timestamp()) {
                // A peer's edit from before this deletion: acknowledged.
                return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
            }
            return Err(anyhow::Error::new(IamRevisionError::IdentityGone));
        }
        Ok(current)
    }

    // An expired immutable STS token is removed; an expired reusable key keeps its tombstone.
    pub(super) async fn prepare_expiry<'record>(&mut self, expiry_record: &'record mut UserIdentity) -> Result<Prepared<'record>> {
        let sts = self.path.starts_with(IAM_CONFIG_STS_PREFIX);
        let previous = &self.previous;
        if previous.deleted {
            if sts && !previous.expires_at.is_zero() && utc_now().is_after(&previous.expires_at) {
                expire_iamsts_config(&self.ctx, self.store, self.path).await?;
            }
            return Ok(Prepared::Finished);
        }
        if previous.timestamp().is_zero() || !previous.credentials.is_expired() {
            return Ok(Prepared::Finished);
        }
        if sts {
            expire_iamsts_config(&self.ctx, self.store, self.path).await?;
            return Ok(Prepared::Finished);
        }
        self.ctx = with_iam_replication_time(&self.ctx, self.previous.timestamp());
        Ok(Prepared::Record(expiry_record))
    }

    // Whether a replicated revocation is older than the stored record, so that it only advances the boundary of the
    // record it keeps. A stale one is refused.
    pub(super) fn revocation_is_retained(&self) -> Result<Option<Timestamp>> {
        let (origin, replicated) = iam_replication_time(&self.ctx);
        if !replicated || !self.previous.timestamp().is_after(&origin) {
            return Ok(None);
        }
        if self.previous.deleted || !origin.is_after(&self.previous.revoked_before) {
            return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
        }
        Ok(Some(origin))
    }

    pub(super) fn prepare_user_revocation<'record>(&mut self, operation: &'record mut IamUserRevocation) -> Result<&'record mut UserIdentity> {
        operation.user_identity = UserIdentity { version: 1, deleted: true, ..Default::default() };
        if let Some(origin) = self.revocation_is_retained()? {
            operation.retained = true;
            self.retained = true;
            operation.user_identity = UserIdentity { version: 1, credentials: self.previous.credentials.clone(), updated_at: self.previous.timestamp(), revoked_before: origin, ..Default::default() };
            self.ctx = with_iam_replication_time(&self.ctx, self.previous.timestamp());
        }
        Ok(&mut operation.user_identity)
    }

    pub(super) async fn prepare_group_revocation<'record>(&mut self, operation: &'record mut IamGroupRevocation) -> Result<&'record mut GroupInfo> {
        let group = self.stored_group().await?;
        if operation.require_empty && !group.deleted && group.members.iter().any(|member| self.member_is_active(&group, member)) {
            return Err(anyhow::Error::new(IamError::GroupNotEmpty));
        }
        operation.group_info = GroupInfo { version: 1, deleted: true, ..Default::default() };
        if let Some(origin) = self.revocation_is_retained()? {
            operation.retained = true;
            self.retained = true;
            operation.group_info = group;
            operation.group_info.revoked_before = origin;
            self.ctx = with_iam_replication_time(&self.ctx, self.previous.timestamp());
        }
        Ok(&mut operation.group_info)
    }

    // The group record stored now (an empty one when there is none).
    pub(super) async fn stored_group(&self) -> Result<GroupInfo> {
        let mut group = GroupInfo::default();
        if let Err(err) = self.store.load_iam_config(&self.ctx, &mut group, self.path).await
            && !s3lite_errkit::has(&err, &ConfigError::NotFound) {
                return Err(err);
            }
        Ok(group)
    }

    // A member of the group that was granted after the revocations of both the member and the group.
    pub(super) fn member_is_active(&self, group: &GroupInfo, member: &str) -> bool {
        let revision = self.store.revision_index().get(&get_user_identity_path(member, REG_USER));
        let granted_at = group.member_grants.get(member).cloned().unwrap_or_default();
        !revision.deleted
            && (revision.revoked_before.is_zero() || granted_at.is_after(&revision.revoked_before))
            && (group.revoked_before.is_zero() || granted_at.is_after(&group.revoked_before))
    }

    // Raises the revocation boundary of a record to the boundary of its context and of the stored revision.
    pub(super) fn raise_revoked_before(&self, revoked_before: &mut Timestamp) {
        if let Some(boundary) = self.ctx.value::<IamRecordBoundary>().map(|boundary| boundary.0)
            && boundary.is_after(&*revoked_before) {
                *revoked_before = boundary;
            }
        if self.previous.revoked_before.is_after(&*revoked_before) {
            *revoked_before = self.previous.revoked_before.clone();
        }
    }
}
