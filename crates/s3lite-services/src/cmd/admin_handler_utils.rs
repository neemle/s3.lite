//! PORT OF go-src/cmd/admin-handler-utils.go (263 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::vendor::errors; // Go stdlib errors: Is
use crate::vendor::net_http::{self, Request}; // net/http
use crate::vendor::net_http::{StatusBadRequest, StatusNotFound, StatusForbidden, StatusServiceUnavailable, StatusConflict};
use crate::kms_go::kes;
use crate::madmin;
use crate::internal::auth;
use crate::internal::config;
use crate::internal::http as xhttp;
use crate::pkg::policy;

// anyhow::Error is not Clone; Go sentinel errors are values that can be passed around freely.
pub trait CloneErr {
    fn clone_err(&self) -> Error;
}
impl CloneErr for Error {
    fn clone_err(&self) -> Error { errors::Shared::wrap(self) }
}

pub use s3lite_types::reloc::usage::OwnedErr;


impl errors::ErrCopy for SRError {
    fn copy_err(&self) -> Error { Error::new(self.clone()) }
}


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

// validateAdminReq will validate request against and return whether it is allowed.
// If any of the supplied actions are allowed it will be successful.
// If nil ObjectLayer is returned, the operation is not permitted.
// When nil ObjectLayer has been returned an error has always been sent to w.
pub async fn validateAdminReq(ctx: &Ctx, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, actions: impl IntoAdminActions) -> (Option<Arc<dyn ObjectLayer>>, auth::Credentials) {
    let actions = actions.into_actions();
    // Get current object layer instance.
    let objectAPI = newObjectLayerFn();
    if objectAPI.is_none() || app().notify.notification_sys.is_none() {
        writeErrorResponseJSON(ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
        return (None, auth::Credentials::default());
    }

    for action in actions.iter() {
        // Validate request signature.
        let (cred, adminAPIErr) = checkAdminRequestAuth(ctx, r, action.clone(), "").await;
        match adminAPIErr {
            ErrNone => {
                return (objectAPI, cred);
            }
            ErrAccessDenied => {
                // Try another
                continue;
            }
            _ => {
                writeErrorResponseJSON(ctx, w, errorCodes.ToAPIErr(adminAPIErr), &r.URL);
                return (None, cred);
            }
        }
    }
    writeErrorResponseJSON(ctx, w, errorCodes.ToAPIErr(ErrAccessDenied), &r.URL);
    (None, auth::Credentials::default())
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
            HTTPStatusCode: StatusBadRequest,
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, config::ErrConfigNotFound>(&err) {
        apiErr = APIError {
            Code: "XMinioConfigNotFoundError".to_string(),
            Description: e.Error(),
            HTTPStatusCode: StatusNotFound,
            ..Default::default()
        };
    } else if let Some(e) = s3lite_errkit::find::<_, config::ErrConfigGeneric>(&err) {
        apiErr = APIError {
            Code: "XMinioConfigError".to_string(),
            Description: e.Error(),
            HTTPStatusCode: StatusBadRequest,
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
            HTTPStatusCode: StatusBadRequest,
            ..Default::default()
        };
    } else {
        if s3lite_errkit::has(&err, &IamError::TooManyPolicies) {
            apiErr = APIError {
                Code: "XMinioAdminInvalidRequest".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionAlreadyRunning) {
            apiErr = APIError {
                Code: "XMinioDecommissionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionComplete) {
            apiErr = APIError {
                Code: "XMinioDecommissionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &PoolOpError::DecommissionRebalanceAlreadyRunning) {
            apiErr = APIError {
                Code: "XMinioDecommissionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &PoolOpError::RebalanceDecommissionAlreadyRunning) {
            apiErr = APIError {
                Code: "XMinioRebalanceNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &ConfigError::NotFound) {
            apiErr = APIError {
                Code: "XMinioConfigError".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusNotFound,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &IamError::IAMActionNotAllowed) {
            apiErr = APIError {
                Code: "XMinioIAMActionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusForbidden,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &IamError::IAMServiceAccountNotAllowed) {
            apiErr = APIError {
                Code: "XMinioIAMServiceAccountNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &IamError::IAMNotInitialized) {
            apiErr = APIError {
                Code: "XMinioIAMNotInitialized".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusServiceUnavailable,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &IamError::PolicyInUse) {
            apiErr = APIError {
                Code: "XMinioIAMPolicyInUse".to_string(),
                Description: "The policy cannot be removed, as it is in use".to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &IamError::SessionPolicyTooLarge) {
            apiErr = APIError {
                Code: "XMinioIAMServiceAccountSessionPolicyTooLarge".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &kes::ErrKeyExists) {
            apiErr = APIError {
                Code: "XMinioKMSKeyExists".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusConflict,
                ..Default::default()
            };

        // Tier admin API errors
        } else if s3lite_errkit::has(&err, &madmin::TierConfigError::NameEmpty) {
            apiErr = APIError {
                Code: "XMinioAdminTierNameEmpty".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &madmin::TierConfigError::InvalidConfig) {
            apiErr = APIError {
                Code: "XMinioAdminTierInvalidConfig".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &madmin::TierConfigError::InvalidConfigVersion) {
            apiErr = APIError {
                Code: "XMinioAdminTierInvalidConfigVersion".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &madmin::TierConfigError::TypeUnsupported) {
            apiErr = APIError {
                Code: "XMinioAdminTierTypeUnsupported".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errIsTierPermError(&err) {
            apiErr = APIError {
                Code: "XMinioAdminTierInsufficientPermissions".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if s3lite_errkit::has(&err, &*errTierInvalidConfig) {
            apiErr = APIError {
                Code: "XMinioAdminTierInvalidConfig".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else {
            apiErr = errorCodes.ToAPIErrWithErr(toAdminAPIErrCode(ctx, &err), Some(&err));
        }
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
    if entity == "" {
        return toAPIError(ctx, anyhow!("error exporting {} with: {}", fname, err));
    }
    toAPIError(ctx, anyhow!("error exporting {} from {} with: {}", entity, fname, err))
}

// wraps import error for more context
pub fn importError(ctx: &Ctx, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity == "" {
        return toAPIError(ctx, anyhow!("error importing {} with: {}", fname, err));
    }
    toAPIError(ctx, anyhow!("error importing {} from {} with: {}", entity, fname, err))
}

// wraps import error for more context
pub fn importErrorWithAPIErr(ctx: &Ctx, apiErr: APIErrorCode, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity == "" {
        return errorCodes.ToAPIErrWithErr(apiErr, Some(&anyhow!("error importing {} with: {}", fname, err)));
    }
    errorCodes.ToAPIErrWithErr(apiErr, Some(&anyhow!("error importing {} from {} with: {}", entity, fname, err)))
}
