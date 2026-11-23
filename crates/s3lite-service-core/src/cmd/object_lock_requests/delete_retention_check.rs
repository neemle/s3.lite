use crate::cmd::*;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use crate::cmd::{AuthCtx, ReqHead, clock_now};
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::reloc::api_errors::ERR_NONE;
use anyhow::{Error, Result};
use s3lite_types::cmd::{ObjectInfo, is_err_object_not_found, is_err_version_not_found};
use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use s3lite_policy::domain::policy;

// A delete request of one object version that has to pass the Object Lock of the stored version.
pub struct DeleteRetentionCheck<'a> {
    pub auth: &'a AuthCtx<'a>,
    pub ctx: &'a Ctx,
    pub request_head: &'a ReqHead,
    pub bucket: &'a str,
    pub object: &'a ObjectToDelete,
}

impl DeleteRetentionCheck<'_> {
    // enforceRetentionBypassForDelete enforces whether an existing object under governance can be deleted
    // with governance bypass headers set in the request.
    // Objects under site wide WORM can never be overwritten.
    // For objects in "Governance" mode, overwrite is allowed if a) object retention date is past OR
    // governance bypass headers are set and user has governance bypass permissions.
    // Objects in "Compliance" mode can be overwritten only if retention date is past.
    // `read_error` is the error of reading the stored version (`stored`).
    pub async fn enforce_bypass(&self, stored: &ObjectInfo, read_error: Option<Error>) -> Result<()> {
        if let Some(read_error) = read_error {
            return Self::tolerate_read_error(stored, read_error);
        }
        if objectlock::get_object_legal_hold_meta(&stored.user_defined).status == *objectlock::LEGAL_HOLD_ON {
            return Err(ObjectLocked::default().into());
        }
        let retention = objectlock::get_object_retention_meta(&stored.user_defined);
        if retention.mode == *objectlock::RET_COMPLIANCE {
            // A protected object version can't be overwritten or deleted by any user, including the root
            // user, and its retention period can't be shortened, until the retention period has passed.
            return self.require_expired(&retention);
        }
        if retention.mode == *objectlock::RET_GOVERNANCE {
            return self.enforce_governance(&retention).await;
        }
        Ok(())
    }

    // The error of reading the stored version is no reason to refuse the delete of a delete marker or of a version
    // that is gone.
    fn tolerate_read_error(stored: &ObjectInfo, read_error: Error) -> Result<()> {
        // A delete marker is read as "method not allowed"; it should be present and valid.
        let is_marker = s3lite_errkit::find::<_, MethodNotAllowed>(&read_error).is_some() && (stored.delete_marker || !stored.version_purge_status.empty());
        if is_marker || is_err_object_not_found(&read_error) || is_err_version_not_found(&read_error) {
            return Ok(());
        }
        Err(read_error)
    }

    fn require_expired(&self, retention: &objectlock::ObjectRetention) -> Result<()> {
        match clock_now(self.ctx) {
            Some(now) if retention.retain_until_date.time < Some(now) => Ok(()),
            _ => Err(ObjectLocked::default().into()),
        }
    }

    // Governance mode protects an object version against most users: whoever sends
    // x-amz-bypass-governance-retention:true and has the s3:BypassGovernanceRetention permission may delete it.
    // https://docs.aws.amazon.com/AmazonS3/latest/dev/object-lock-overview.html#object-lock-retention-modes
    async fn enforce_governance(&self, retention: &objectlock::ObjectRetention) -> Result<()> {
        if !objectlock::is_object_lock_governance_bypass_set(&self.request_head.headers) {
            return self.require_expired(retention);
        }
        let req_info = logger::request_info(self.ctx);
        req_info.set_bucket_name(self.bucket.to_string());
        req_info.set_object_name(self.object.object_name.clone());
        if self.auth.iam.request_auth.authorize_request(self.auth, self.ctx, self.request_head, policy::BYPASS_GOVERNANCE_RETENTION_ACTION).await != ERR_NONE {
            return Err(AuthTokenError::Authentication.into());
        }
        Ok(())
    }
}
