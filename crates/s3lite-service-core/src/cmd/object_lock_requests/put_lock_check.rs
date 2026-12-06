use crate::cmd::*;
use crate::internal::http as xhttp;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use crate::cmd::{ReqHead, clock_now};
use s3lite_types::reloc::api_errors::ERR_NONE;
use s3lite_ctx::Ctx;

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
            || self.replica_trusted && !xhttp::hdr::get(&self.request_head.headers, xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get()).is_empty()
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
        if retention_holds(&retention, clock_now(self.ctx)) {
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
        clock_now(self.ctx)
            .map(|now| PutObjectLock { mode: retention_cfg.mode, retain_until: objectlock::RetentionDate { time: Some(now + retention_cfg.validity) }, legal_hold })
            .ok_or(ERR_OBJECT_LOCKED)
    }
}

/// Whether the retention protects the version at `now`; without a clock nothing can be proven to have expired.
fn retention_holds(retention: &objectlock::ObjectRetention, now: Option<s3lite_time::Timestamp>) -> bool {
    now.is_none_or(|now| retention_active_at(retention, now))
}

#[cfg(test)]
#[path = "put_lock_check_tests.rs"]
mod put_lock_check_tests;
