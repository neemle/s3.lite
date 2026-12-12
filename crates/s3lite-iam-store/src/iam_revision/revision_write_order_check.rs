use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use std::any::Any;
use crate::internal::auth;
use s3lite_ports::cmd::iam_cache::iam_replication_time;
use crate::iam_revision::iam_deletion::{check_iam_parent_revision, load_iam_revision, set_iam_record_updated_at, with_iam_replication_time};
use crate::iam_revision::iam_revision_error::IamRevisionError;
use crate::iam_revision::record_facts::RecordFacts;
use crate::iam_revision::ordered::Ordered;
use crate::iam_revision::revision_write::RevisionWrite;
use crate::iam_group_revision::IamGroupMustExist;

impl RevisionWrite<'_> {
    // Reads when the record was updated and whether it is a tombstone, after raising its revocation boundary.
    pub(super) async fn read_facts(&self, record: &mut (dyn Any + Send + Sync)) -> Result<RecordFacts> {
        if let Some(identity) = record.downcast_mut::<UserIdentity>() {
            self.raise_revoked_before(&mut identity.revoked_before);
            return Ok(RecordFacts { updated_at: identity.updated_at.clone(), deleted: identity.deleted });
        }
        if let Some(group) = record.downcast_mut::<GroupInfo>() {
            if !group.deleted {
                merge_iam_group_mutation(&self.ctx, &self.group_to_merge().await?, group);
            }
            self.raise_revoked_before(&mut group.revoked_before);
            return Ok(RecordFacts { updated_at: group.updated_at.clone(), deleted: group.deleted });
        }
        if let Some(mapped_policy) = record.downcast_mut::<MappedPolicy>() {
            return Ok(RecordFacts { updated_at: mapped_policy.updated_at.clone(), deleted: mapped_policy.deleted });
        }
        if let Some(policy_doc) = record.downcast_mut::<PolicyDoc>() {
            return Ok(RecordFacts { updated_at: policy_doc.update_date.clone(), deleted: policy_doc.deleted });
        }
        Err(anyhow::Error::new(RequestError::InvalidArgument))
    }

    // The stored record a group change is merged with.
    async fn group_to_merge(&self) -> Result<GroupInfo> {
        let stored = self.stored_group().await?;
        if self.ctx.value::<IamGroupMustExist>().is_some() && (stored.deleted || stored.version == 0) {
            return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
        }
        Ok(stored)
    }

    pub(super) fn check_sts_ordering(&mut self, deleted: bool) -> Result<()> {
        if !self.path.starts_with(IAM_CONFIG_STS_PREFIX) {
            return Ok(());
        }
        if self.previous.deleted && !deleted {
            // STS access keys identify immutable tokens, not reusable user names.
            return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
        }
        if deleted {
            // STS keys are immutable. A delayed revocation must also defeat a
            // replayed creation that was recorded with a newer event timestamp.
            let (origin, replicated) = iam_replication_time(&self.ctx);
            if replicated && self.previous.timestamp().is_after(&origin) {
                self.ctx = with_iam_replication_time(&self.ctx, self.previous.timestamp());
            }
        }
        Ok(())
    }

    // Gives the record the revision it is stored under, or finds that there is nothing to store.
    pub(super) async fn order_against_previous(&self, record: &mut (dyn Any + Send + Sync), facts: &mut RecordFacts) -> Result<Ordered> {
        let (origin, replicated) = iam_replication_time(&self.ctx);
        if replicated {
            self.order_replicated(record, facts, origin).await
        } else {
            Ok(self.order_local(record, facts))
        }
    }

    pub(super) async fn order_replicated(&self, record: &mut (dyn Any + Send + Sync), facts: &mut RecordFacts, origin: Timestamp) -> Result<Ordered> {
        let previous = &self.previous;
        facts.updated_at = origin.clone();
        set_iam_record_updated_at(record, &facts.updated_at);
        if previous.timestamp().is_after(&origin) || (previous.deleted && !facts.deleted && !origin.is_after(&previous.timestamp())) {
            return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
        }
        if self.path.starts_with(IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX) && !facts.deleted && !previous.credentials.access_key.is_empty() && previous.timestamp().is_equal(&origin) {
            // Duplicate service snapshots are acknowledgements, not new creates
            // or edits. Reload the winner without writing, so even a stale
            // sibling cache is refreshed by the retry before acknowledging it.
            self.store.load_iam_config(&self.ctx, record, self.path).await?;
            return Ok(Ordered::Finished);
        }
        if previous.deleted && facts.deleted && !origin.is_after(&previous.timestamp()) {
            // An already-applied tombstone needs no further persistent write.
            self.keep_previous_boundary(record);
            return Ok(Ordered::Finished);
        }
        Ok(Ordered::Proceed)
    }

    pub(super) fn order_local(&self, record: &mut (dyn Any + Send + Sync), facts: &mut RecordFacts) -> Ordered {
        let previous = &self.previous;
        if previous.deleted && facts.deleted {
            // A peer notification without an originating revision must not
            // advance a tombstone past a subsequent deliberate recreation.
            facts.updated_at = previous.timestamp();
            set_iam_record_updated_at(record, &facts.updated_at);
            self.keep_previous_boundary(record);
            return Ordered::Finished;
        }
        if facts.updated_at.is_zero() {
            facts.updated_at = utc_now();
            set_iam_record_updated_at(record, &facts.updated_at);
        }
        if !facts.updated_at.is_after(&previous.timestamp()) {
            facts.updated_at = previous.timestamp() + std::time::Duration::from_nanos(1);
            set_iam_record_updated_at(record, &facts.updated_at);
        }
        Ordered::Proceed
    }

    // A tombstone that is not rewritten keeps the revocation boundary of the stored one.
    pub(super) fn keep_previous_boundary(&self, record: &mut (dyn Any + Send + Sync)) {
        if let Some(identity) = record.downcast_mut::<UserIdentity>() {
            identity.revoked_before = self.previous.revoked_before.clone();
        }
        if let Some(group) = record.downcast_mut::<GroupInfo>() {
            group.revoked_before = self.previous.revoked_before.clone();
        }
    }

    // The type specific part of storing the record: tombstones drop what they must not keep, live records are checked
    // against their parent.
    pub(super) async fn complete_record(&mut self, record: &mut (dyn Any + Send + Sync), facts: &mut RecordFacts) -> Result<()> {
        if let Some(identity) = record.downcast_mut::<UserIdentity>() {
            return self.complete_identity(identity, facts).await;
        }
        if let Some(group) = record.downcast_mut::<GroupInfo>() {
            if facts.deleted {
                group.revoked_before = facts.updated_at.clone();
                group.members = Vec::new();
                group.member_grants = HashMap::new();
            }
            return Ok(());
        }
        if record.is::<MappedPolicy>() && !facts.deleted {
            return self.check_mapping_parent(record, facts).await;
        }
        Ok(())
    }

    pub(super) async fn complete_identity(&mut self, identity: &mut UserIdentity, facts: &RecordFacts) -> Result<()> {
        if facts.deleted {
            // Retain only the parent name for root-account exclusion during heal.
            identity.credentials = auth::Credentials { parent_user: self.previous.credentials.parent_user.clone(), ..Default::default() };
            identity.revoked_before = facts.updated_at.clone();
            if self.path.starts_with(IAM_CONFIG_STS_PREFIX) {
                self.carry_sts_expiry(identity);
            }
            return Ok(());
        }
        if !identity.credentials.session_token.is_empty() && identity.credentials.claims.is_empty() {
            let claims = extract_jwt_claims(self.auth, identity)?;
            identity.credentials.claims = claims.map().into_iter().collect();
        }
        check_iam_parent_revision(self.auth, &self.ctx, self.store, &identity.credentials).await
    }

    // Carry expiry when a revocation arrives before the token itself.
    // It is safe to forget this key only after its signed lifetime.
    pub(super) fn carry_sts_expiry(&mut self, identity: &mut UserIdentity) {
        let expiration = self.previous.credentials.expiration.clone();
        if !expiration.is_zero() && !expiration.is_equal(&*TIME_SENTINEL) && (expiration + GLOBAL_MAX_SKEW_TIME).is_after(&identity.expires_at) {
            identity.expires_at = expiration + GLOBAL_MAX_SKEW_TIME;
        }
        if self.previous.expires_at.is_after(&identity.expires_at) {
            identity.expires_at = self.previous.expires_at.clone();
        }
        if !identity.expires_at.is_zero() {
            self.opts = vec![Options { ttl: std::cmp::max(1, identity.expires_at.until_now().as_secs_f64() as i64 + 1) }];
        }
    }

    // A mapping is stored only below a live parent, and newer than the parent's revocation.
    pub(super) async fn check_mapping_parent(&self, record: &mut (dyn Any + Send + Sync), facts: &mut RecordFacts) -> Result<()> {
        let parent_path = iam_mapping_parent_path(self.path);
        if parent_path.is_empty() {
            return Ok(());
        }
        let parent = load_iam_revision(&self.ctx, self.store, &parent_path).await?;
        if parent.deleted {
            return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
        }
        if !parent.revoked_before.is_zero() && !facts.updated_at.is_after(&parent.revoked_before) {
            let (_, replicated) = iam_replication_time(&self.ctx);
            if replicated {
                return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
            }
            facts.updated_at = parent.revoked_before + std::time::Duration::from_nanos(1);
            set_iam_record_updated_at(record, &facts.updated_at);
        }
        Ok(())
    }
}
