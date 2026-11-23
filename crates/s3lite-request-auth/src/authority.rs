//! The request authentication as the narrow ports of the core see it: forwards to the free functions of this crate.
#![warn(unused_must_use)]
use s3lite_service_core::cmd::{AuthCtx, iam};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::RequestAuthorization;
use crate::Engine as _;
use crate::cmd::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use s3lite_service_core::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_types::reloc::api_errors::APIErrorCode;

/// The request authentication of this server (stateless: everything it reads comes with the `AuthCtx`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RequestAuthority;

s3lite_service_core::impl_hub_any!(RequestAuthority);

#[async_trait::async_trait]
impl RequestAuthorization for RequestAuthority {
    async fn authorize_request(&self, auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, action: policy::Action) -> APIErrorCode {
        crate::lowered::authorize_request_with(auth, ctx, request_head, action).await
    }
    async fn metrics_request_authenticate(&self, auth: &AuthCtx<'_>, ctx: &Ctx, request: &ReqHead) -> Result<(Option<s3lite_auth::jwt::MapClaims>, Vec<String>, bool)> {
        crate::jwt::metrics_request_authenticate_with(auth, ctx, request).await
    }
}

/// Installs the request authentication into the IAM context (the composition root and the test beds call it once).
pub fn install_request_auth(iam: &IamState) {
    iam.request_auth.svc_set(Some(std::sync::Arc::new(RequestAuthority)));
}
