//! PORT OF go-src/cmd/admin-handler-utils.go (263 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::kms_go::kes;
use crate::admin_types;
use crate::internal::config;
use crate::pkg::policy;

// Go variadic `actions ...policy.AdminAction`: accept a single action, an array, a slice or a Vec.
pub trait IntoAdminActions {
    fn into_actions(self) -> Vec<policy::AdminAction>;
}
impl IntoAdminActions for policy::AdminAction {
    fn into_actions(self) -> Vec<policy::AdminAction> { vec![self] }
}
impl IntoAdminActions for Vec<policy::AdminAction> {
    fn into_actions(self) -> Vec<policy::AdminAction> { self }
}
impl<const N: usize> IntoAdminActions for [policy::AdminAction; N] {
    fn into_actions(self) -> Vec<policy::AdminAction> { self.into_iter().collect() }
}
impl<const N: usize> IntoAdminActions for &[policy::AdminAction; N] {
    fn into_actions(self) -> Vec<policy::AdminAction> { self.to_vec() }
}
impl IntoAdminActions for &[policy::AdminAction] {
    fn into_actions(self) -> Vec<policy::AdminAction> { self.to_vec() }
}

pub use s3lite_types::reloc::usage::AdminError;

pub fn to_admin_api_err(ctx: &Ctx, err: impl std::borrow::Borrow<Error>) -> APIError {
    let err: &Error = err.borrow();
    // (err == nil case is unrepresentable here; see toAdminAPIErrOpt)
    let api_err: APIError;
    if let Some(e) = s3lite_errkit::find::<_, policy::Error>(&err) {
        api_err = APIError {
            code: "XMinioMalformedIAMPolicy".to_string(),
            description: e.error(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, config::ErrConfigNotFound>(&err) {
        api_err = APIError {
            code: "XMinioConfigNotFoundError".to_string(),
            description: e.error(),
            http_status_code: http_status(::http::StatusCode::NOT_FOUND),
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, config::ErrConfigGeneric>(&err) {
        api_err = APIError {
            code: "XMinioConfigError".to_string(),
            description: e.error(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, AdminError>(&err) {
        api_err = APIError {
            code: e.code.clone(),
            description: e.message.clone(),
            http_status_code: e.status_code,
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, SRError>(&err) {
        api_err = ERROR_CODES.to_api_err_with_err(e.code, e.cause.as_deref());
    } else if let Some(e) = s3lite_errkit::find::<_, DecomError>(&err) {
        api_err = APIError {
            code: "XMinioDecommissionNotAllowed".to_string(),
            description: e.err.clone(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::TooManyPolicies) {
        api_err = APIError {
            code: "XMinioAdminInvalidRequest".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionAlreadyRunning) {
        api_err = APIError {
            code: "XMinioDecommissionNotAllowed".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionComplete) {
        api_err = APIError {
            code: "XMinioDecommissionNotAllowed".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionRebalanceAlreadyRunning) {
        api_err = APIError {
            code: "XMinioDecommissionNotAllowed".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::RebalanceDecommissionAlreadyRunning) {
        api_err = APIError {
            code: "XMinioRebalanceNotAllowed".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &ConfigError::NotFound) {
        api_err = APIError {
            code: "XMinioConfigError".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::NOT_FOUND),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::IAMActionNotAllowed) {
        api_err = APIError {
            code: "XMinioIAMActionNotAllowed".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::FORBIDDEN),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::IAMServiceAccountNotAllowed) {
        api_err = APIError {
            code: "XMinioIAMServiceAccountNotAllowed".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::IAMNotInitialized) {
        api_err = APIError {
            code: "XMinioIAMNotInitialized".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::SERVICE_UNAVAILABLE),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::PolicyInUse) {
        api_err = APIError {
            code: "XMinioIAMPolicyInUse".to_string(),
            description: "The policy cannot be removed, as it is in use".to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::SessionPolicyTooLarge) {
        api_err = APIError {
            code: "XMinioIAMServiceAccountSessionPolicyTooLarge".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &kes::ERR_KEY_EXISTS) {
        api_err = APIError {
            code: "XMinioKMSKeyExists".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::CONFLICT),
            ..Default::default()
        };

    // Tier admin API errors
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::NameEmpty) {
        api_err = APIError {
            code: "XMinioAdminTierNameEmpty".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::InvalidConfig) {
        api_err = APIError {
            code: "XMinioAdminTierInvalidConfig".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::InvalidConfigVersion) {
        api_err = APIError {
            code: "XMinioAdminTierInvalidConfigVersion".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::TypeUnsupported) {
        api_err = APIError {
            code: "XMinioAdminTierTypeUnsupported".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if err_is_tier_perm_error(err) {
        api_err = APIError {
            code: "XMinioAdminTierInsufficientPermissions".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &*ERR_TIER_INVALID_CONFIG) {
        api_err = APIError {
            code: "XMinioAdminTierInvalidConfig".to_string(),
            description: err.to_string(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else {
        api_err = ERROR_CODES.to_api_err_with_err(to_admin_api_err_code(ctx, err), Some(err));
    }
    api_err
}

// toAdminAPIErrCode - converts ErasureError::WriteQuorum error to admin API
// specific error.
pub(crate) fn to_admin_api_err_code(ctx: &Ctx, err: &Error) -> APIErrorCode {
    if s3lite_errkit::has(err, &ErasureError::WriteQuorum) {
        return ERR_ADMIN_CONFIG_NO_QUORUM;
    }
    to_api_error_code(ctx, err)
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
