use crate::cmd::*;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use crate::cmd::{ReqHead, clock_now, get_condition_values, object_locked};
use s3lite_rpc_proto::cmd::AuthTokenError;
use anyhow::Result;
use s3lite_types::cmd::ObjectInfo;
use chrono::SecondsFormat;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_auth::auth;
use s3lite_policy::domain::policy;
use crate::cmd::object_lock_requests::remaining_retention::remaining_retention_days;

// What the stored retention allows a PutObjectRetention request to do.
enum BypassVerdict {
    Free,
    Locked,
    NeedsPermission,
}

#[cfg(test)]
#[path = "put_retention_policy_tests.rs"]
mod put_retention_policy_tests;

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
        // (An async body is made again in every test binary that calls it: the decisions are made by the plain function.)
        futures::future::OptionFuture::from(self.action_args(action, bucket, object, objectlock::utc_now_ntp).map(|args| self.iam.iam_sys.is_allowed(args))).await.unwrap_or(false)
    }

    // The arguments of the check of `action`; none for a caller without an access key or when the clock cannot be read.
    fn action_args(&self, action: policy::Action, bucket: &str, object: &str, clock: fn() -> Result<Timestamp>) -> Option<policy::Args> {
        if self.cred.access_key.is_empty() {
            return None;
        }
        let now = clock().ok()?;
        let mut conditions = get_condition_values(self.iam, self.request_head, "", self.cred);
        conditions.insert("object-lock-mode".to_string(), vec![self.retention.mode.to_string()]);
        let until = self.retention.retain_until_date.time.unwrap_or_else(wire_zero_time);
        conditions.insert("object-lock-retain-until-date".to_string(), vec![until.to_rfc3339_opts(SecondsFormat::Secs, true)]);
        conditions.insert("object-lock-remaining-retention-days".to_string(), vec![remaining_retention_days(until, now).to_string()]);
        Some(policy::Args {
            account_name: self.cred.access_key.clone(),
            groups: self.cred.groups.clone(),
            action,
            bucket_name: bucket.to_string(),
            condition_values: conditions,
            object_name: object.to_string(),
            is_owner: self.owner,
            claims: self.cred.claims.clone(),
            ..Default::default()
        })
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
        match self.bypass_verdict(&stored_retention, clock_now(ctx)) {
            BypassVerdict::Free => Ok(()),
            BypassVerdict::Locked => Err(object_locked(&stored.bucket, &stored.name, &stored.version_id)),
            BypassVerdict::NeedsPermission => {
                if self.is_action_allowed(policy::BYPASS_GOVERNANCE_RETENTION_ACTION, &stored.bucket, &stored.name).await {
                    Ok(())
                } else {
                    Err(AuthTokenError::Authentication.into())
                }
            }
        }
    }

    // What the stored retention allows the request to change at `now` (none: the clock could not be read).
    fn bypass_verdict(&self, stored_retention: &objectlock::ObjectRetention, now: Option<Timestamp>) -> BypassVerdict {
        // Without a clock nothing can be proven to have expired.
        let Some(now) = now else { return BypassVerdict::Locked };
        if stored_retention.retain_until_date.time < Some(now) {
            return BypassVerdict::Free;
        }
        let weakens = self.retention.mode != stored_retention.mode || self.retention.retain_until_date.time < stored_retention.retain_until_date.time;
        if !weakens {
            return BypassVerdict::Free;
        }
        // Compliance retention mode cannot be changed or shortened.
        // https://docs.aws.amazon.com/AmazonS3/latest/dev/object-lock-overview.html#object-lock-retention-modes
        if stored_retention.mode != *objectlock::RET_GOVERNANCE {
            return BypassVerdict::Locked;
        }
        // https://docs.aws.amazon.com/AmazonS3/latest/userguide/object-lock.html#object-lock-bypass-governance
        if !objectlock::is_object_lock_governance_bypass_set(&self.request_head.headers) {
            return BypassVerdict::Locked;
        }
        BypassVerdict::NeedsPermission
    }
}
