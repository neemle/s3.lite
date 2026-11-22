//! PORT OF go-src/cmd/admin-handler-utils.go (263 lines)
#![warn(unused_must_use)]
use s3lite_types::reloc::api_errors::APIError;
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_etcd::cmd::ConfigError;
use s3lite_service_core::cmd::DecomError;
use s3lite_types::reloc::api_errors::ERROR_CODES;
use s3lite_types::reloc::api_errors::ERR_ADMIN_CONFIG_NO_QUORUM;
use s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG;
use s3lite_types::domain::types::ErasureError;
use anyhow::Error;
use s3lite_types::domain::types::IamError;
use s3lite_service_core::cmd::PoolOpError;
use crate::SRError;
use anyhow::anyhow;
use s3lite_types::reloc::api_errors::http_status;
use s3lite_service_core::cmd::to_api_error;
use s3lite_service_core::cmd::to_api_error_code;
use s3lite_ctx::Ctx;
use s3lite_crypto::kms_go::kes;
use s3lite_admin_types as admin_types;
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

// An answer the admin API gives for a known error value: the S3 error code, the HTTP status, and either a fixed text or
// the error's own message.
struct KnownErrorAnswer {
    matches: fn(&Error) -> bool,
    code: &'static str,
    status: ::http::StatusCode,
    fixed_description: Option<&'static str>,
}

impl KnownErrorAnswer {
    fn answer(&self, err: &Error) -> APIError {
        APIError {
            code: self.code.to_string(),
            description: self.fixed_description.map_or_else(|| err.to_string(), str::to_string),
            http_status_code: http_status(self.status),
            ..Default::default()
        }
    }
}

macro_rules! known_error {
    ($matcher:expr => $code:literal, $status:ident) => {
        KnownErrorAnswer { matches: $matcher, code: $code, status: ::http::StatusCode::$status, fixed_description: None }
    };
    ($matcher:expr => $code:literal, $status:ident, $description:literal) => {
        KnownErrorAnswer { matches: $matcher, code: $code, status: ::http::StatusCode::$status, fixed_description: Some($description) }
    };
}

// Errors of a known value, checked in order after the typed errors.
const KNOWN_ERRORS: &[KnownErrorAnswer] = &[
    known_error!(|err| s3lite_errkit::has(err, &IamError::TooManyPolicies) => "XMinioAdminInvalidRequest", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &PoolOpError::DecommissionAlreadyRunning) => "XMinioDecommissionNotAllowed", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &PoolOpError::DecommissionComplete) => "XMinioDecommissionNotAllowed", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &PoolOpError::DecommissionRebalanceAlreadyRunning) => "XMinioDecommissionNotAllowed", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &PoolOpError::RebalanceDecommissionAlreadyRunning) => "XMinioRebalanceNotAllowed", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &ConfigError::NotFound) => "XMinioConfigError", NOT_FOUND),
    known_error!(|err| s3lite_errkit::has(err, &IamError::IAMActionNotAllowed) => "XMinioIAMActionNotAllowed", FORBIDDEN),
    known_error!(|err| s3lite_errkit::has(err, &IamError::IAMServiceAccountNotAllowed) => "XMinioIAMServiceAccountNotAllowed", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &IamError::IAMNotInitialized) => "XMinioIAMNotInitialized", SERVICE_UNAVAILABLE),
    known_error!(|err| s3lite_errkit::has(err, &IamError::PolicyInUse) => "XMinioIAMPolicyInUse", BAD_REQUEST, "The policy cannot be removed, as it is in use"),
    known_error!(|err| s3lite_errkit::has(err, &IamError::SessionPolicyTooLarge) => "XMinioIAMServiceAccountSessionPolicyTooLarge", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &kes::ERR_KEY_EXISTS) => "XMinioKMSKeyExists", CONFLICT),
    // Tier admin API errors
    known_error!(|err| s3lite_errkit::has(err, &admin_types::TierConfigError::NameEmpty) => "XMinioAdminTierNameEmpty", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &admin_types::TierConfigError::InvalidConfig) => "XMinioAdminTierInvalidConfig", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &admin_types::TierConfigError::InvalidConfigVersion) => "XMinioAdminTierInvalidConfigVersion", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &admin_types::TierConfigError::TypeUnsupported) => "XMinioAdminTierTypeUnsupported", BAD_REQUEST),
    known_error!(err_is_tier_perm_error => "XMinioAdminTierInsufficientPermissions", BAD_REQUEST),
    known_error!(|err| s3lite_errkit::has(err, &*ERR_TIER_INVALID_CONFIG) => "XMinioAdminTierInvalidConfig", BAD_REQUEST),
];

// Errors that carry their own answer, checked in order before the known values.
const TYPED_ERRORS: &[fn(&Error) -> Option<APIError>] = &[
    |err| {
        s3lite_errkit::find::<_, policy::Error>(err).map(|policy_error| APIError {
            code: "XMinioMalformedIAMPolicy".to_string(),
            description: policy_error.error(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        })
    },
    |err| {
        s3lite_errkit::find::<_, config::ErrConfigNotFound>(err).map(|config_error| APIError {
            code: "XMinioConfigNotFoundError".to_string(),
            description: config_error.error(),
            http_status_code: http_status(::http::StatusCode::NOT_FOUND),
            ..Default::default()
        })
    },
    |err| {
        s3lite_errkit::find::<_, config::ErrConfigGeneric>(err).map(|config_error| APIError {
            code: "XMinioConfigError".to_string(),
            description: config_error.error(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        })
    },
    |err| {
        s3lite_errkit::find::<_, AdminError>(err).map(|admin_error| APIError {
            code: admin_error.code.clone(),
            description: admin_error.message.clone(),
            http_status_code: admin_error.status_code,
            ..Default::default()
        })
    },
    |err| s3lite_errkit::find::<_, SRError>(err).map(|replication_error| ERROR_CODES.to_api_err_with_err(replication_error.code, Some(replication_error.cause.as_ref()))),
    |err| {
        s3lite_errkit::find::<_, DecomError>(err).map(|decommission_error| APIError {
            code: "XMinioDecommissionNotAllowed".to_string(),
            description: decommission_error.err.clone(),
            http_status_code: http_status(::http::StatusCode::BAD_REQUEST),
            ..Default::default()
        })
    },
];

pub fn to_admin_api_err(ctx: &Ctx, err: impl std::borrow::Borrow<Error>) -> APIError {
    let err: &Error = err.borrow();
    // (err == nil case is unrepresentable here; see toAdminAPIErrOpt)
    if let Some(typed_answer) = TYPED_ERRORS.iter().find_map(|typed| typed(err)) {
        return typed_answer;
    }
    if let Some(known) = KNOWN_ERRORS.iter().find(|known| (known.matches)(err)) {
        return known.answer(err);
    }
    ERROR_CODES.to_api_err_with_err(to_admin_api_err_code(ctx, err), Some(err))
}

// toAdminAPIErrCode - converts ErasureError::WriteQuorum error to admin API
// specific error.
pub fn to_admin_api_err_code(ctx: &Ctx, err: &Error) -> APIErrorCode {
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
