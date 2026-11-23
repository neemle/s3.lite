#![warn(unused_must_use)]
use crate::internal::http as xhttp;
use anyhow::anyhow;
use crate::cmd::hub_ports::{
    LifecycleSysHandle, PoolDecommissionControl, ReplicationStatsReports, RequestAuthorization,
    TierLookup,
};
use crate::cmd::lowered::{get_opts, to_api_error_code};
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_types::bucket_meta_ports::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_bucket_types::bucket_meta_types::retention_active_at;
use s3lite_bucket_types::object_lock_overwrite::{go_zero_time, is_not_found_or_marker};
use s3lite_bucket_types::object_lock_put::{LockResult, PutObjectLock};
use s3lite_bucket_types::timestamps::timestamp_is_zero;
use s3lite_kernel::domain::kernel::objnames::is_dir_object;
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::hubs::iam::RequestAuthorizer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION, ERR_OBJECT_LOCKED};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::cmd::AuthCtx;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_types::reloc::api_errors::ERR_NONE;
use anyhow::Error;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage::ObjectToDelete;
use crate::cmd::ReqHead;
use anyhow::Result;
use crate::cmd::clock_now;
use crate::cmd::get_condition_values;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use crate::cmd::object_locked;
use s3lite_time::Timestamp;
use chrono::SecondsFormat;
use s3lite_ctx::Ctx;
use s3lite_auth::auth;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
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

// The days from `now` to `until`, rounded up, for "object-lock-remaining-retention-days".
// Clearing retention (<Retention/>) has a zero RetainUntilDate, which must
// evaluate as 0 remaining days rather than a large positive math.Abs delta
// from year 0001.
fn remaining_retention_days(until: Timestamp, now: Timestamp) -> i64 {
    if timestamp_is_zero(&until) || until <= now {
        return 0;
    }
    // Time.Sub saturates after about 292 years. Count whole nanoseconds in 128 bits instead so
    // maximum-retention policies also apply to distant RFC3339 dates; a started day counts as a day.
    const DAY_NANOS: i128 = 86_400 * 1_000_000_000;
    let seconds = i128::from(until.timestamp() - now.timestamp());
    let nanos = seconds * 1_000_000_000 + i128::from(until.timestamp_subsec_nanos()) - i128::from(now.timestamp_subsec_nanos());
    ((nanos + DAY_NANOS - 1) / DAY_NANOS) as i64
}

/// A write whose retention and legal-hold headers are checked against the bucket configuration and the stored version.
pub struct PutLockCheck<'a> {
    pub buckets: &'a BucketsState,
    pub ctx: &'a Ctx,
    pub request_head: &'a ReqHead,
    pub bucket: &'a str,
    pub object: &'a str,
    pub get_object_info_fn: &'a GetObjectInfoFn,
    /// The outcome of the s3:PutObjectRetention permission check (ERR_NONE when granted).
    pub retention_perm_err: APIErrorCode,
    /// The outcome of the s3:PutObjectLegalHold permission check (ERR_NONE when granted).
    pub legal_hold_perm_err: APIErrorCode,
    pub replica_trusted: bool,
}

impl PutLockCheck<'_> {
    // checkPutObjectLockAllowed enforces object retention policy and legal hold policy
    // for requests with WORM headers
    // See https://docs.aws.amazon.com/AmazonS3/latest/dev/object-lock-managing.html for the spec.
    // For non-existing objects with object retention headers set, this method returns the lock if bucket has
    // locking enabled and user has requisite permissions (s3:PutObjectRetention)
    // If object exists on object store and site wide WORM enabled - this method
    // returns an error. For objects in "Governance" mode, overwrite is allowed if the retention date has expired.
    // For objects in "Compliance" mode, retention date cannot be shortened, and mode cannot be altered.
    // For objects with legal hold header set, the s3:PutObjectLegalHold permission is expected to be set
    // Both legal hold and retention can be applied independently on an object
    pub async fn run(&self) -> LockResult<PutObjectLock> {
        let retention_requested = self.retention_requested();
        let legal_hold_requested = objectlock::is_object_lock_legal_hold_requested(&self.request_head.headers);

        let Ok(retention_cfg) = self.buckets.bucket_object_lock_sys.get_value(self.bucket).await else {
            return Err(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION);
        };
        if !retention_cfg.lock_enabled {
            // If this not a WORM enabled bucket, we should return right here.
            let refused = legal_hold_requested || retention_requested;
            return if refused { Err(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION) } else { Ok(PutObjectLock::default()) };
        }

        let options = self.version_options().await?;
        let mut lock = PutObjectLock::default();
        if !options.version_id.is_empty() && !self.replica_trusted {
            lock = self.stored_lock(options).await?;
        }
        let mut requested_hold = objectlock::ObjectLegalHold::default();
        if legal_hold_requested {
            requested_hold = self.requested_legal_hold()?;
            lock.legal_hold = requested_hold.clone();
            Self::granted(self.legal_hold_perm_err)?;
        }
        if retention_requested {
            return self.requested_lock(requested_hold);
        }
        self.unrequested_lock(retention_cfg, lock)
    }

    // The lock of a write that asks for no retention: a replica keeps the legal hold only, any other write inherits the
    // default retention of the bucket when it has one.
    pub fn unrequested_lock(&self, retention_cfg: objectlock::Retention, lock: PutObjectLock) -> LockResult<PutObjectLock> {
        if self.replica_trusted { // replica inherits retention metadata only from source
            return Ok(PutObjectLock { legal_hold: lock.legal_hold, ..Default::default() });
        }
        if retention_cfg.validity > chrono::Duration::zero() {
            return self.inherited_lock(retention_cfg, lock.legal_hold);
        }
        Ok(lock)
    }

    pub fn retention_requested(&self) -> bool {
        // A timestamp without a value is a replicated retention removal.
        objectlock::is_object_lock_retention_requested(&self.request_head.headers)
            || self.replica_trusted && !xhttp::hdr::get(&self.request_head.headers, xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP).is_empty()
    }

    pub fn granted(permission_error: APIErrorCode) -> LockResult<()> {
        if permission_error == ERR_NONE { Ok(()) } else { Err(permission_error) }
    }

    pub async fn version_options(&self) -> LockResult<ObjectOptions> {
        let mut options = get_opts(self.buckets, self.ctx, self.request_head, self.bucket, self.object)
            .await
            .map_err(|error| to_api_error_code(self.ctx, error))?;
        if is_dir_object(self.object) && options.version_id.is_empty() {
            options.version_id = NULL_VERSION_ID.to_string();
        }
        Ok(options)
    }

    // The lock of the stored version, which an overwrite keeps unless the request replaces it. A locked version cannot be
    // overwritten.
    pub async fn stored_lock(&self, options: ObjectOptions) -> LockResult<PutObjectLock> {
        let stored = match (self.get_object_info_fn)(self.ctx.clone(), self.bucket.to_string(), self.object.to_string(), options).await {
            Ok(object_info) => object_info,
            Err(error) if is_not_found_or_marker(&error) => return Ok(PutObjectLock::default()),
            Err(error) => return Err(to_api_error_code(self.ctx, error)),
        };
        let retention = objectlock::get_object_retention_meta(&stored.user_defined);
        let Some(now) = clock_now(self.ctx) else { return Err(ERR_OBJECT_LOCKED) };
        if retention_active_at(&retention, now) {
            return Err(ERR_OBJECT_LOCKED);
        }
        let legal_hold = objectlock::get_object_legal_hold_meta(&stored.user_defined);
        // Disallow overwriting an object on legal hold
        if legal_hold.status == *objectlock::LEGAL_HOLD_ON {
            return Err(ERR_OBJECT_LOCKED);
        }
        Ok(PutObjectLock { mode: retention.mode, retain_until: retention.retain_until_date, legal_hold })
    }

    pub fn requested_legal_hold(&self) -> LockResult<objectlock::ObjectLegalHold> {
        objectlock::parse_object_lock_legal_hold_headers(&self.request_head.headers).map_err(|error| to_api_error_code(self.ctx, error))
    }

    // The retention of the headers, with the legal hold of the headers (parsed by the caller).
    pub fn requested_lock(&self, legal_hold: objectlock::ObjectLegalHold) -> LockResult<PutObjectLock> {
        // With replicaTrusted only the "headers missing" error is tolerated.
        let (mode, retain_until) = match objectlock::parse_object_lock_retention_headers(&self.request_head.headers, self.replica_trusted) {
            Ok(parsed) => parsed,
            Err(error) if self.replica_trusted && s3lite_errkit::has(&error, &objectlock::ObjectLockError::ObjectLockInvalidHeaders) => {
                (objectlock::RetMode::default(), objectlock::RetentionDate::default())
            }
            Err(error) => return Err(to_api_error_code(self.ctx, error)),
        };
        Self::granted(self.retention_perm_err)?;
        Ok(PutObjectLock { mode, retain_until, legal_hold })
    }

    // Inherit retention from the bucket configuration. A legal-hold header
    // on the same request, ON or OFF, is independent of retention and must
    // not suppress the default (#165).
    pub fn inherited_lock(&self, retention_cfg: objectlock::Retention, legal_hold: objectlock::ObjectLegalHold) -> LockResult<PutObjectLock> {
        Self::granted(self.retention_perm_err)?;
        let Some(now) = clock_now(self.ctx) else { return Err(ERR_OBJECT_LOCKED) };
        Ok(PutObjectLock {
            mode: retention_cfg.mode,
            retain_until: objectlock::RetentionDate { time: Some(now + retention_cfg.validity) },
            legal_hold,
        })
    }
}
