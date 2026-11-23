//! Narrow port of the request authentication (core cut): what the core itself asks of the signature verification, the token checks
//! and the authorization of a request. The implementation lives in s3lite-request-auth and is installed in the IAM context.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::cmd::auth_types::ReqHead;
use crate::cmd::lowered::AuthCtx;
use s3lite_host_ports::hub_any::HubAny;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_types::reloc::api_errors::APIErrorCode;

/// The authorization of an already identified request.
#[async_trait::async_trait]
pub trait RequestAuthorization: Send + Sync {
    /// Whether the caller of `request_head` may do `action` (the API error code of the refusal, `ERR_NONE` when allowed).
    async fn authorize_request(&self, auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action) -> APIErrorCode;
    /// The identification of a metrics scrape: the token claims, the groups of the user and whether it is the owner.
    async fn metrics_request_authenticate(&self, auth: &AuthCtx<'_>, ctx: &Ctx, request: &ReqHead) -> Result<(Option<s3lite_auth::jwt::MapClaims>, Vec<String>, bool)>;
}

/// Everything the request authentication offers, as the one object the IAM context holds.
pub trait RequestAuthHandle: HubAny + RequestAuthorization + Send + Sync {}
impl<T: HubAny + RequestAuthorization + Send + Sync> RequestAuthHandle for T {}
