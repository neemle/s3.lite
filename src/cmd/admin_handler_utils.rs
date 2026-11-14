//! PORT OF go-src/cmd/admin-handler-utils.go (263 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::Context;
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

// OwnedErr - type-preserving copy of an error value we only hold by reference (Go passes `error` values around freely;
// anyhow::Error is not Clone). Replaces the lossy `anyhow!("{}", err)` / `anyhow!(err.to_string())` idiom: typed errors
// registered with errors::RegisterCloneable (see registerErrorCloners) keep their concrete type, io errors their kind.
pub fn OwnedErr<T: errors::ErrCopy + ?Sized>(e: &T) -> Error {
    errors::OwnedErr(e)
}

impl errors::ErrCopy for StorageErr {
    fn copy_err(&self) -> Error { self.clone_err() }
}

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
pub async fn validateAdminReq(ctx: &Context, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, actions: impl IntoAdminActions) -> (Option<Arc<dyn ObjectLayer>>, auth::Credentials) {
    let actions = actions.into_actions();
    // Get current object layer instance.
    let objectAPI = newObjectLayerFn();
    if objectAPI.is_none() || globalNotificationSys.is_none() {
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

// AdminError - is a generic error for all admin APIs.
#[derive(Debug, Clone, Default)]
pub struct AdminError {
    pub Code: String,
    pub Message: String,
    pub StatusCode: i32,
}

impl AdminError {
    pub fn Error(&self) -> String {
        self.Message.clone()
    }
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for AdminError {}

pub fn toAdminAPIErr(ctx: &Context, err: impl crate::vendor::errors::IntoOwnedErr) -> APIError {
    let err = crate::vendor::errors::IntoOwnedErr::into_owned_err(err);
    // (err == nil case is unrepresentable here; see toAdminAPIErrOpt)
    let apiErr: APIError;
    if let Some(e) = err.downcast_ref::<policy::Error>() {
        apiErr = APIError {
            Code: "XMinioMalformedIAMPolicy".to_string(),
            Description: e.Error(),
            HTTPStatusCode: StatusBadRequest,
            ..Default::default()
        };
    } else if let Some(e) = err.downcast_ref::<config::ErrConfigNotFound>() {
        apiErr = APIError {
            Code: "XMinioConfigNotFoundError".to_string(),
            Description: e.Error(),
            HTTPStatusCode: StatusNotFound,
            ..Default::default()
        };
    } else if let Some(e) = err.downcast_ref::<config::ErrConfigGeneric>() {
        apiErr = APIError {
            Code: "XMinioConfigError".to_string(),
            Description: e.Error(),
            HTTPStatusCode: StatusBadRequest,
            ..Default::default()
        };
    } else if let Some(e) = err.downcast_ref::<AdminError>() {
        apiErr = APIError {
            Code: e.Code.clone(),
            Description: e.Message.clone(),
            HTTPStatusCode: e.StatusCode,
            ..Default::default()
        };
    } else if let Some(e) = err.downcast_ref::<SRError>() {
        apiErr = errorCodes.ToAPIErrWithErr(e.Code, e.Cause.as_deref());
    } else if let Some(e) = err.downcast_ref::<decomError>() {
        apiErr = APIError {
            Code: "XMinioDecommissionNotAllowed".to_string(),
            Description: e.Err.clone(),
            HTTPStatusCode: StatusBadRequest,
            ..Default::default()
        };
    } else {
        if errors::Is(&err, &errTooManyPolicies) {
            apiErr = APIError {
                Code: "XMinioAdminInvalidRequest".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &errDecommissionAlreadyRunning) {
            apiErr = APIError {
                Code: "XMinioDecommissionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &errDecommissionComplete) {
            apiErr = APIError {
                Code: "XMinioDecommissionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &errDecommissionRebalanceAlreadyRunning) {
            apiErr = APIError {
                Code: "XMinioDecommissionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &errRebalanceDecommissionAlreadyRunning) {
            apiErr = APIError {
                Code: "XMinioRebalanceNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &errConfigNotFound) {
            apiErr = APIError {
                Code: "XMinioConfigError".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusNotFound,
                ..Default::default()
            };
        } else if errors::Is(&err, &errIAMActionNotAllowed) {
            apiErr = APIError {
                Code: "XMinioIAMActionNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusForbidden,
                ..Default::default()
            };
        } else if errors::Is(&err, &errIAMServiceAccountNotAllowed) {
            apiErr = APIError {
                Code: "XMinioIAMServiceAccountNotAllowed".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &errIAMNotInitialized) {
            apiErr = APIError {
                Code: "XMinioIAMNotInitialized".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusServiceUnavailable,
                ..Default::default()
            };
        } else if errors::Is(&err, &errPolicyInUse) {
            apiErr = APIError {
                Code: "XMinioIAMPolicyInUse".to_string(),
                Description: "The policy cannot be removed, as it is in use".to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &errSessionPolicyTooLarge) {
            apiErr = APIError {
                Code: "XMinioIAMServiceAccountSessionPolicyTooLarge".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &kes::ErrKeyExists) {
            apiErr = APIError {
                Code: "XMinioKMSKeyExists".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusConflict,
                ..Default::default()
            };

        // Tier admin API errors
        } else if errors::Is(&err, &madmin::ErrTierNameEmpty) {
            apiErr = APIError {
                Code: "XMinioAdminTierNameEmpty".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &madmin::ErrTierInvalidConfig) {
            apiErr = APIError {
                Code: "XMinioAdminTierInvalidConfig".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &madmin::ErrTierInvalidConfigVersion) {
            apiErr = APIError {
                Code: "XMinioAdminTierInvalidConfigVersion".to_string(),
                Description: err.to_string(),
                HTTPStatusCode: StatusBadRequest,
                ..Default::default()
            };
        } else if errors::Is(&err, &madmin::ErrTierTypeUnsupported) {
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
        } else if errors::Is(&err, &errTierInvalidConfig) {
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

// toAdminAPIErrCode - converts errErasureWriteQuorum error to admin API
// specific error.
pub fn toAdminAPIErrCode(ctx: &Context, err: &Error) -> APIErrorCode {
    if errors::Is(err, &errErasureWriteQuorum) {
        return ErrAdminConfigNoQuorum;
    }
    toAPIErrorCode(ctx, err)
}

// wraps export error for more context
pub fn exportError(ctx: &Context, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity == "" {
        return toAPIError(ctx, anyhow!("error exporting {} with: {}", fname, err));
    }
    toAPIError(ctx, anyhow!("error exporting {} from {} with: {}", entity, fname, err))
}

// wraps import error for more context
pub fn importError(ctx: &Context, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity == "" {
        return toAPIError(ctx, anyhow!("error importing {} with: {}", fname, err));
    }
    toAPIError(ctx, anyhow!("error importing {} from {} with: {}", entity, fname, err))
}

// wraps import error for more context
pub fn importErrorWithAPIErr(ctx: &Context, apiErr: APIErrorCode, err: impl std::fmt::Display, fname: &str, entity: &str) -> APIError {
    if entity == "" {
        return errorCodes.ToAPIErrWithErr(apiErr, Some(&anyhow!("error importing {} with: {}", fname, err)));
    }
    errorCodes.ToAPIErrWithErr(apiErr, Some(&anyhow!("error importing {} from {} with: {}", entity, fname, err)))
}
