use crate::cmd::{ALGORITHM, ReqHead, header_values, parse_authorization, request_date, signed_headers};
use ::http::{HeaderMap, HeaderName, Method, Uri};
use s3lite_types::reloc::api_errors::{
    ERR_ACCESS_DENIED, ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_MALFORMED_DATE, ERR_MISSING_DATE_HEADER, ERR_SIGNATURE_DOES_NOT_MATCH,
    ERR_SIGNATURE_VERSION_NOT_SUPPORTED, ERR_UNSIGNED_HEADERS,
};
use s3s_sigv4::CredentialV4;
use crate::cmd::Scope;
use crate::check_scope;
use s3lite_types::reloc::api_errors::{ERR_INVALID_ACCESS_KEY_ID, ERR_INVALID_SERVICE_S3, ERR_INVALID_SERVICE_STS};
use crate::auth_handler::{check_admin_request_auth_with, signed_sts_caller};
use crate::cmd::{AppState, AuthCtx, Payload, signed_header_names, verify_header_v4};
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::lowered::validate_admin_signature_with;
use bytes::Bytes;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy::SERVER_INFO_ADMIN_ACTION;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_KEY_DISABLED, ERR_NONE};
use sha2::{Digest, Sha256};

mod sigv4_header_parsing;
mod sigv4_admin_and_sts;
use sigv4_header_parsing::{head, now, request_head};
