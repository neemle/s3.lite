use crate::common::{app, header_of, reply, serve};
use bytes::Bytes;
use s3lite_http::internal::handlers;
use s3lite_kernel::pkg::env;
use std::sync::Arc;

/// Holds the global env lock and the installed trust policy; restores "unset" when dropped.
pub(super) struct Policy {
    pub(super) _guard: parking_lot::MutexGuard<'static, ()>,
}

impl Policy {
/// Installs the policy for `S3LITE_API_TRUSTED_PROXIES=value` ("" = unset) and returns it with the verdict.
    pub(super) fn set(value: &str) -> (Policy, anyhow::Result<()>) {
        let guard = env::lock_set_env();
        env::set_env_on();
        if value.is_empty() {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(handlers::ENV_TRUSTED_PROXIES) };
        } else {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::set_var(handlers::ENV_TRUSTED_PROXIES, value) };
        }
        let verdict = match handlers::SourceTrust::from_env().1 {
            Some(error) => Err(error),
            None => Ok(()),
        };
        (Policy { _guard: guard }, verdict)
    }
}

impl Drop for Policy {
    fn drop(&mut self) {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var(handlers::ENV_TRUSTED_PROXIES) };
    }
}
