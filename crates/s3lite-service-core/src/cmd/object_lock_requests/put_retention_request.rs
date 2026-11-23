use crate::cmd::*;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use crate::cmd::{ReqHead, clock_now, get_condition_values, object_locked};
use s3lite_rpc_proto::cmd::AuthTokenError;
use anyhow::Result;
use s3lite_types::cmd::ObjectInfo;
use chrono::SecondsFormat;
use s3lite_ctx::Ctx;
use s3lite_auth::auth;
use s3lite_policy::domain::policy;
use crate::cmd::object_lock_requests::remaining_retention::remaining_retention_days;

// A PutObjectRetention request: the retention it asks for and who asks.
pub struct PutRetentionRequest<'a> {
    pub iam: &'a IamState,
    pub request_head: &'a ReqHead,
    pub retention: &'a objectlock::ObjectRetention,
    pub cred: &'a auth::Credentials,
    pub owner: bool,
}

impl PutRetentionRequest<'_> {
    // isRetentionActionAllowed evaluates action for a PutObjectRetention request
    // with the object-lock condition keys derived from the requested retention.
    // The keys come from the request, not from the stored version, so the
    // handler can decide s3:PutObjectRetention before reading any object state.
    pub async fn is_action_allowed(&self, action: policy::Action, bucket: &str, object: &str) -> bool {
        if self.cred.access_key.is_empty() {
            return false;
        }
        let Ok(now) = objectlock::utc_now_ntp() else { return false };
        let mut conditions = get_condition_values(self.iam, self.request_head, "", self.cred);
        conditions.insert("object-lock-mode".to_string(), vec![self.retention.mode.to_string()]);
        let until = self.retention.retain_until_date.time.unwrap_or_else(go_zero_time);
        conditions.insert("object-lock-retain-until-date".to_string(), vec![until.to_rfc3339_opts(SecondsFormat::Secs, true)]);
        conditions.insert("object-lock-remaining-retention-days".to_string(), vec![remaining_retention_days(until, now).to_string()]);
        self.iam.iam_sys.is_allowed(policy::Args {
            account_name: self.cred.access_key.clone(),
            groups: self.cred.groups.clone(),
            action,
            bucket_name: bucket.to_string(),
            condition_values: conditions,
            object_name: object.to_string(),
            is_owner: self.owner,
            claims: self.cred.claims.clone(),
            ..Default::default()
        }).await
    }

    // enforceRetentionBypassForPut enforces the stored retention of oi against a
    // PutObjectRetention request. The caller must already hold
    // s3:PutObjectRetention; this only decides changes that depend on the stored
    // state. Expired or absent retention may be changed freely. Unexpired
    // GOVERNANCE retention may be shortened, removed or have its mode changed only
    // with the bypass header and s3:BypassGovernanceRetention. Unexpired
    // COMPLIANCE retention may only be extended.
    pub async fn enforce_bypass(&self, ctx: &Ctx, stored: &ObjectInfo) -> Result<()> {
        let stored_retention = objectlock::get_object_retention_meta(&stored.user_defined);
        if !stored_retention.mode.valid() {
            return Ok(());
        }
        let locked = || object_locked(&stored.bucket, &stored.name, &stored.version_id);
        let Some(now) = clock_now(ctx) else { return Err(locked()) };
        if stored_retention.retain_until_date.time < Some(now) {
            return Ok(());
        }
        let weakens = self.retention.mode != stored_retention.mode || self.retention.retain_until_date.time < stored_retention.retain_until_date.time;
        if !weakens {
            return Ok(());
        }
        // Compliance retention mode cannot be changed or shortened.
        // https://docs.aws.amazon.com/AmazonS3/latest/dev/object-lock-overview.html#object-lock-retention-modes
        if stored_retention.mode != *objectlock::RET_GOVERNANCE {
            return Err(locked());
        }
        // https://docs.aws.amazon.com/AmazonS3/latest/userguide/object-lock.html#object-lock-bypass-governance
        if !objectlock::is_object_lock_governance_bypass_set(&self.request_head.headers) {
            return Err(locked());
        }
        if !self.is_action_allowed(policy::BYPASS_GOVERNANCE_RETENTION_ACTION, &stored.bucket, &stored.name).await {
            return Err(AuthTokenError::Authentication.into());
        }
        Ok(())
    }
}
