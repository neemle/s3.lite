//! Items lowered out of `cmd/auth_handler/auth_head` so that the crates form a DAG (services split, phase A).

use s3lite_types::reloc::api_errors::APIErrorCode;
use crate::cmd::AuthCtx;
use s3lite_types::reloc::api_errors::ERR_NONE;
use crate::cmd::ReqHead;
use crate::cmd::Payload;
use crate::cmd::Scope;
use crate::cmd::verify_header_v4;
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_ctx::Ctx;

/// The caller of a request to the admin surfaces (admin REST, KMS, batch jobs): SigV4 in the header for the service `s3`,
/// over the payload hash the client declares. Anything else (presigned, SigV2, anonymous, JWT) is denied. The caller is
/// recorded in the request info of the context.
pub async fn validate_admin_signature_with(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, region: &str) -> (auth::Credentials, bool, APIErrorCode) {
    let what = (Scope { service: "s3", region }, Payload::Declared);
    let (cred, owner, s3_err) = verify_header_v4(auth, ctx, head, what).await;
    if s3_err != ERR_NONE {
        return (cred, owner, s3_err);
    }
    let info = logger::request_info(ctx);
    info.set_cred(cred.clone());
    info.set_owner(owner);
    info.set_region(auth.host.site.snapshot().region());
    (cred, owner, ERR_NONE)
}
