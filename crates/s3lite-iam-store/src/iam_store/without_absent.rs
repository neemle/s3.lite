use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::internal::auth;
use crate::iam_store::constants::{MAX_SERVICE_ACCOUNT_EXPIRY, MIN_SERVICE_ACCOUNT_EXPIRY};
use crate::iam_store::svc_acct_error::SvcAcctError;

// The credentials of an account listing carry neither the secret key nor the session token.
pub(super) fn without_secrets(mut credentials: auth::Credentials) -> auth::Credentials {
    credentials.secret_key = String::new();
    credentials.session_token = String::new();
    credentials
}

// A user or config record that is not there yet is not a failure of a lookup.
pub(super) fn is_absent(error: &Error) -> bool {
    s3lite_errkit::has(error, &IamError::NoSuchUser) || s3lite_errkit::has(error, &ConfigError::NotFound)
}

// Passes an absence on and turns any other failure into an error that aborts the load.
pub(super) fn reject_unless_absent(error: Option<Error>) -> std::result::Result<Option<Error>, Error> {
    match error {
        Some(error) if !is_absent(&error) => Err(error),
        other => Ok(other),
    }
}

pub fn validate_svc_expiration_in_utc(ctx: &Ctx, expiration_in_utc: Timestamp) -> Result<()> {
    let (_, replicated) = iam_replication_time(ctx);
    if replicated {
        // Issuance limits were checked at the source. Keep its absolute
        // expiration, even if it has passed: persisting the newer expired
        // identity denies the older credential and lets ordinary cleanup
        // retain a tombstone. Rejecting it could leave an old key alive.
        return Ok(());
    }
    if expiration_in_utc.is_zero() || expiration_in_utc.is_equal(&*TIME_SENTINEL) {
        // Service accounts might not have expiration in older releases.
        return Ok(());
    }

    let current_time = Timestamp::now();
    let min_expiration = current_time + *MIN_SERVICE_ACCOUNT_EXPIRY;
    let max_expiration = current_time + *MAX_SERVICE_ACCOUNT_EXPIRY;
    if expiration_in_utc.is_before(&min_expiration) || expiration_in_utc.is_after(&max_expiration) {
        return Err(anyhow::Error::new(SvcAcctError::InvalidExpiration));
    }

    Ok(())
}
