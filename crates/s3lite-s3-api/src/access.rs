//! The hooks of our IAM: the secret key of an access key (`S3Auth`, s3s verifies the signature with it) and the
//! authorization of the operation (`S3Access`: session token, IAM and bucket policy through the existing functions).
use s3lite_services::cmd::HostPorts;
use s3lite_types::reloc::api_errors::{
    ERR_ACCESS_DENIED, ERR_ACCESS_KEY_DISABLED, ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_IAM_NOT_INITIALIZED, ERR_INVALID_ACCESS_KEY_ID, ERR_NONE,
    ERR_SERVER_NOT_INITIALIZED,
};
use crate::access_table::{actions_of, api_name};
use crate::call::{Call, SharedCall};
use crate::ctx::{new_ctx, Prepared};
use crate::errors::{from_code, from_code_in};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{authorize_request_with, sigv4_verify, AppState, AuthCtx, ReqHead};
use s3lite_services::internal::{auth, logger};
use s3s::access::{S3Access, S3AccessContext};
use s3s::auth::{S3Auth, SecretKey};
use s3s::path::S3Path;
use s3s::{s3_error, S3Result};

/// The identity the access check resolved, kept in the request extensions for the operation (ListBuckets filters with it).
#[derive(Clone)]
pub(crate) struct Caller {
    pub cred: auth::Credentials,
    pub owner: bool,
}

pub(crate) struct IamAuth {
    pub state: &'static AppState,
}

#[async_trait::async_trait]
impl S3Auth for IamAuth {
    async fn get_secret_key(&self, access_key: &str) -> S3Result<SecretKey> {
        let state = self.state;
        let root = state.iam.active_cred.read().clone();
        if root.access_key == access_key {
            return Ok(SecretKey::from(root.secret_key));
        }
        let iam = state.iam.iam_sys.read().clone().ok_or_else(|| from_code(ERR_SERVER_NOT_INITIALIZED))?;
        if !iam.initialized() {
            return Err(from_code(ERR_IAM_NOT_INITIALIZED)); // clients retry the 503 while the server comes up
        }
        match iam.check_key(&Ctx::background(), access_key).await {
            Ok((user, true)) => Ok(SecretKey::from(user.credentials.secret_key.clone())),
            // valid credentials of a disabled account answer differently from an unknown key
            Ok((user, false)) if user.credentials.status == auth::ACCOUNT_OFF => Err(from_code(ERR_ACCESS_KEY_DISABLED)),
            Ok(_) => Err(from_code(ERR_INVALID_ACCESS_KEY_ID)),
            Err(_) => Err(from_code(ERR_IAM_NOT_INITIALIZED)),
        }
    }
}

/// Operations that authorize inside, at the point the old handler did (request tags of the write, existing tags, versioned
/// actions, the answer for an anonymous caller that depends on whether the key exists, the actions of every object of a
/// batch ...): the access hook only identifies the caller for them. Each lane adds its operations here and removes them from
/// `access_table::PLAIN_ACTIONS`.
const SELF_AUTHORIZING: [&str; 16] = [
    "PutBucketTagging",
    "PutObject",
    "CreateMultipartUpload",
    "CopyObject",
    "GetObject",
    "HeadObject",
    "GetObjectAttributes",
    "SelectObjectContent",
    "DeleteObject",
    "DeleteObjects",
    "PutObjectTagging",
    "GetObjectTagging",
    "DeleteObjectTagging",
    "PutObjectRetention",
    "GetObjectAcl",
    "PutObjectAcl",
];

pub(crate) struct IamAccess {
    pub state: &'static AppState,
}

#[async_trait::async_trait]
impl S3Access for IamAccess {
    async fn check(&self, context: &mut S3AccessContext<'_>) -> S3Result<()> {
        let op = context.s3_op().name().to_string();
        if op == "PostObject" {
            return Ok(()); // the form is signed by its fields: `post::post_object` identifies and authorizes the caller
        }
        let call: SharedCall = Call::of(context.extensions_mut());
        let (bucket, key) = split(context.s3_path());
        let prepared = prepare(&call, &op, (&bucket, &key));
        call.identify(&prepared, api_name(&op), &bucket);
        if needs_storage(&op) {
            require_storage(self.state)?;
        }
        check_region(self.state.host_ports(), &prepared.head, &op)?;
        let access_key = context.credentials().map(|credentials| credentials.access_key.clone());
        let caller = identify(self.state, &prepared.ctx, &prepared.head, access_key.as_deref()).await?;
        if op == "ListBuckets" && caller.cred.access_key.is_empty() {
            return Err(s3_error!(AccessDenied));
        }
        if op != "ListBuckets" && !SELF_AUTHORIZING.contains(&op.as_str()) {
            authorize(self.state, &prepared.ctx, &prepared.head, &op).await?;
        }
        context.extensions_mut().insert(caller);
        context.extensions_mut().insert(prepared);
        Ok(())
    }
}

/// The original server looks for its object layer in the handler of every operation it serves, deleting the website of a
/// bucket excepted; an operation it does not serve is NotImplemented in any state.
fn needs_storage(op: &str) -> bool {
    op != "DeleteBucketWebsite" && (op == "ListBuckets" || SELF_AUTHORIZING.contains(&op) || !actions_of(op).is_empty())
}

/// The server listens before it has its object layer: until then an operation is refused ahead of authorization, as the
/// original does. An operation that got further would find no object layer and panic (`Cx::of`).
pub(crate) fn require_storage(state: &AppState) -> S3Result<()> {
    state.infra.object_layer().map(|_| ()).ok_or_else(|| from_code(ERR_SERVER_NOT_INITIALIZED))
}

/// The context of the operation: the request info carries the API name of the old handlers, the request id and the target.
fn prepare(call: &Call, op: &str, target: (&str, &str)) -> Prepared {
    let ctx = new_ctx(call.state.host_ports(), call.state.host_ports(), api_name(op), target, &call.head, Some(call.id.clone()));
    Prepared { ctx, head: call.head.clone(), state: call.state, host: call.host }
}

fn split(path: &S3Path) -> (String, String) {
    let bucket = path.get_bucket_name().unwrap_or_default().to_string();
    (bucket, path.get_object_key().unwrap_or_default().to_string())
}

/// The credentials of the access key (session token and claims are checked here), recorded in the request info.
pub(crate) async fn identify(state: &AppState, ctx: &Ctx, head: &ReqHead, access_key: Option<&str>) -> S3Result<Caller> {
    let host = state.host_ports();
    let info = logger::request_info(ctx);
    info.set_region(host.site.snapshot().region());
    let Some(ak) = access_key else {
        return Ok(Caller { cred: auth::Credentials::default(), owner: false });
    };
    let (cred, owner, error) = sigv4_verify::check_key_valid(&AuthCtx::of(state), ctx, &head.session_token(), ak).await;
    if error != ERR_NONE {
        return Err(from_code(error));
    }
    info.set_cred(cred.clone());
    info.set_owner(owner);
    Ok(Caller { cred, owner })
}

/// The plain action(s) of the operation: any of them allows it.
async fn authorize(state: &AppState, ctx: &Ctx, head: &ReqHead, op: &str) -> S3Result<()> {
    let actions = actions_of(op);
    if actions.is_empty() {
        return Err(s3_error!(NotImplemented));
    }
    logger::request_info(ctx).set_region(String::new()); // the location constraint belongs to CreateBucket alone
    let auth = AuthCtx::of(state);
    let mut verdict = ERR_ACCESS_DENIED;
    for action in actions {
        match authorize_request_with(&auth, ctx, head, action).await {
            ERR_NONE => return Ok(()),
            denied => verdict = denied,
        }
    }
    Err(from_code(verdict))
}

/// The credential of a browser form (`x-amz-credential`) is in the region of the site as well.
pub(crate) fn check_form_region(cfg: HostPorts<'_>, credential: &str) -> S3Result<()> {
    let site = cfg.site.snapshot().region();
    match sigv4_verify::credential_region(credential) {
        Some(region) if !sigv4_verify::region_matches(&region, &site) => Err(from_code_in(&site, ERR_AUTHORIZATION_HEADER_MALFORMED)),
        _ => Ok(()),
    }
}

/// The signing region must be the one of the site (an empty site region accepts any); ListBuckets and GetBucketLocation take
/// a signature of any region, as the clients that look the region up sign with a default.
fn check_region(cfg: HostPorts<'_>, head: &ReqHead, op: &str) -> S3Result<()> {
    let site = if matches!(op, "ListBuckets" | "GetBucketLocation") { String::new() } else { cfg.site.snapshot().region() };
    match sigv4_verify::signed_region(head) {
        Some(region) if !sigv4_verify::region_matches(&region, &site) => Err(from_code_in(&site, ERR_AUTHORIZATION_HEADER_MALFORMED)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod not_ready_tests;
#[cfg(test)]
mod tests;
