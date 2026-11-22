//! PORT OF go-src/cmd/admin-handler-utils.go (263 lines)
#![warn(unused_must_use)]
use s3lite_types::reloc::api_errors::APIError;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_types::reloc::api_errors::ERROR_CODES;
use s3lite_service_core::cmd::KnownErrorAnswer;
use anyhow::anyhow;
use s3lite_service_core::cmd::to_api_error;
use s3lite_ctx::Ctx;
use s3lite_crypto::kms_go::kes;
use s3lite_admin_types;
use crate::internal::config;
use s3lite_policy::domain::policy;

// Go variadic `actions ...policy.AdminAction`: accept a single action or an array.
pub trait IntoAdminActions {
    fn into_actions(self) -> Vec<policy::AdminAction>;
}
impl IntoAdminActions for policy::AdminAction {
    fn into_actions(self) -> Vec<policy::AdminAction> { vec![self] }
}
impl<const N: usize> IntoAdminActions for [policy::AdminAction; N] {
    fn into_actions(self) -> Vec<policy::AdminAction> { self.into_iter().collect() }
}

pub use s3lite_types::reloc::usage::AdminError;



macro_rules! known_error {
    ($matcher:expr => $code:literal, $status:ident) => {
        KnownErrorAnswer { matches: $matcher, code: $code, status: ::http::StatusCode::$status, fixed_description: None }
    };
    ($matcher:expr => $code:literal, $status:ident, $description:literal) => {
        KnownErrorAnswer { matches: $matcher, code: $code, status: ::http::StatusCode::$status, fixed_description: Some($description) }
    };
}





// wraps export error for more context
pub fn export_error(ctx: &Ctx, error: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity.is_empty() {
        return to_api_error(ctx, anyhow!("error exporting {fname} with: {error}"));
    }
    to_api_error(ctx, anyhow!("error exporting {entity} from {fname} with: {error}"))
}

// wraps import error for more context
pub fn import_error(ctx: &Ctx, error: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity.is_empty() {
        return to_api_error(ctx, anyhow!("error importing {fname} with: {error}"));
    }
    to_api_error(ctx, anyhow!("error importing {entity} from {fname} with: {error}"))
}

// wraps import error for more context
pub fn import_error_with_api_err(_ctx: &Ctx, api_err: APIErrorCode, error: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity.is_empty() {
        return ERROR_CODES.to_api_err_with_err(api_err, Some(&anyhow!("error importing {fname} with: {error}")));
    }
    ERROR_CODES.to_api_err_with_err(api_err, Some(&anyhow!("error importing {entity} from {fname} with: {error}")))
}
