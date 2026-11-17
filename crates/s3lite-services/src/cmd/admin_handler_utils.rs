//! PORT OF go-src/cmd/admin-handler-utils.go (263 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::kms_go::kes;
use crate::admin_types;
use crate::internal::auth;
use crate::internal::config;
use crate::internal::http as xhttp;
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

pub fn toAdminAPIErr(ctx: &Ctx, err: impl std::borrow::Borrow<Error>) -> APIError {
    let err: &Error = err.borrow();
    // (err == nil case is unrepresentable here; see toAdminAPIErrOpt)
    let apiErr: APIError;
    if let Some(e) = s3lite_errkit::find::<_, policy::Error>(&err) {
        apiErr = APIError {
            Code: "XMinioMalformedIAMPolicy".to_string(),
            Description: e.Error(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, config::ErrConfigNotFound>(&err) {
        apiErr = APIError {
            Code: "XMinioConfigNotFoundError".to_string(),
            Description: e.Error(),
            HTTPStatusCode: http_status(::http::StatusCode::NOT_FOUND),
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, config::ErrConfigGeneric>(&err) {
        apiErr = APIError {
            Code: "XMinioConfigError".to_string(),
            Description: e.Error(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, AdminError>(&err) {
        apiErr = APIError {
            Code: e.Code.clone(),
            Description: e.Message.clone(),
            HTTPStatusCode: e.StatusCode,
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, SRError>(&err) {
        apiErr = errorCodes.ToAPIErrWithErr(e.Code, e.Cause.as_deref());
    } else if let Some(e) = s3lite_errkit::find::<_, decomError>(&err) {
        apiErr = APIError {
            Code: "XMinioDecommissionNotAllowed".to_string(),
            Description: e.Err.clone(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::TooManyPolicies) {
        apiErr = APIError {
            Code: "XMinioAdminInvalidRequest".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionAlreadyRunning) {
        apiErr = APIError {
            Code: "XMinioDecommissionNotAllowed".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionComplete) {
        apiErr = APIError {
            Code: "XMinioDecommissionNotAllowed".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionRebalanceAlreadyRunning) {
        apiErr = APIError {
            Code: "XMinioDecommissionNotAllowed".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &PoolOpError::RebalanceDecommissionAlreadyRunning) {
        apiErr = APIError {
            Code: "XMinioRebalanceNotAllowed".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &ConfigError::NotFound) {
        apiErr = APIError {
            Code: "XMinioConfigError".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::NOT_FOUND),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::IAMActionNotAllowed) {
        apiErr = APIError {
            Code: "XMinioIAMActionNotAllowed".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::FORBIDDEN),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::IAMServiceAccountNotAllowed) {
        apiErr = APIError {
            Code: "XMinioIAMServiceAccountNotAllowed".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::IAMNotInitialized) {
        apiErr = APIError {
            Code: "XMinioIAMNotInitialized".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::SERVICE_UNAVAILABLE),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::PolicyInUse) {
        apiErr = APIError {
            Code: "XMinioIAMPolicyInUse".to_string(),
            Description: "The policy cannot be removed, as it is in use".to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &IamError::SessionPolicyTooLarge) {
        apiErr = APIError {
            Code: "XMinioIAMServiceAccountSessionPolicyTooLarge".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &kes::ErrKeyExists) {
        apiErr = APIError {
            Code: "XMinioKMSKeyExists".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::CONFLICT),
            ..Default::default()
        };

    // Tier admin API errors
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::NameEmpty) {
        apiErr = APIError {
            Code: "XMinioAdminTierNameEmpty".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::InvalidConfig) {
        apiErr = APIError {
            Code: "XMinioAdminTierInvalidConfig".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::InvalidConfigVersion) {
        apiErr = APIError {
            Code: "XMinioAdminTierInvalidConfigVersion".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &admin_types::TierConfigError::TypeUnsupported) {
        apiErr = APIError {
            Code: "XMinioAdminTierTypeUnsupported".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if errIsTierPermError(err) {
        apiErr = APIError {
            Code: "XMinioAdminTierInsufficientPermissions".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else if s3lite_errkit::has(&err, &*errTierInvalidConfig) {
        apiErr = APIError {
            Code: "XMinioAdminTierInvalidConfig".to_string(),
            Description: err.to_string(),
            HTTPStatusCode: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        };
    } else {
        apiErr = errorCodes.ToAPIErrWithErr(toAdminAPIErrCode(ctx, err), Some(err));
    }
    apiErr
}

// toAdminAPIErrCode - converts ErasureError::WriteQuorum error to admin API
// specific error.
pub fn toAdminAPIErrCode(ctx: &Ctx, err: &Error) -> APIErrorCode {
    if s3lite_errkit::has(err, &ErasureError::WriteQuorum) {
        return ErrAdminConfigNoQuorum;
    }
    toAPIErrorCode(ctx, err)
}

// wraps export error for more context
pub fn exportError(ctx: &Ctx, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity.is_empty() {
        return toAPIError(ctx, anyhow!("error exporting {fname} with: {err}"));
    }
    toAPIError(ctx, anyhow!("error exporting {entity} from {fname} with: {err}"))
}

// wraps import error for more context
pub fn importError(ctx: &Ctx, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity.is_empty() {
        return toAPIError(ctx, anyhow!("error importing {fname} with: {err}"));
    }
    toAPIError(ctx, anyhow!("error importing {entity} from {fname} with: {err}"))
}

// wraps import error for more context
pub fn importErrorWithAPIErr(ctx: &Ctx, apiErr: APIErrorCode, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity.is_empty() {
        return errorCodes.ToAPIErrWithErr(apiErr, Some(&anyhow!("error importing {fname} with: {err}")));
    }
    errorCodes.ToAPIErrWithErr(apiErr, Some(&anyhow!("error importing {entity} from {fname} with: {err}")))
}
