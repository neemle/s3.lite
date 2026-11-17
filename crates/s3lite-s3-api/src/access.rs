//! The hooks of our IAM: the secret key of an access key (`S3Auth`, s3s verifies the signature with it) and the
//! authorization of the operation (`S3Access`: session token, IAM and bucket policy through the existing functions).
use s3lite_types::reloc::api_errors::{
    ErrAccessDenied, ErrAccessKeyDisabled, ErrAuthorizationHeaderMalformed, ErrIAMNotInitialized, ErrInvalidAccessKeyID, ErrNone,
    ErrServerNotInitialized,
};
use crate::access_table::{actions_of, api_name};
use crate::call::{Call, SharedCall};
use crate::ctx::{new_ctx, Prepared};
use crate::errors::from_code;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{
    isRequestPresignedSignatureV4, isRequestSignatureV4, parseCredentialHeader, parsePreSignV4, parseSignV4, serviceS3, AppState,
    authorizeRequestWith, checkKeyValidWith, AuthCtx,
};
use s3lite_services::internal::{auth, http as xhttp, logger};
use s3lite_services::vendor::net_http as nh;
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
        if root.AccessKey == access_key {
            return Ok(SecretKey::from(root.SecretKey));
        }
        let iam = state.iam.iam_sys.read().clone().ok_or_else(|| from_code(ErrServerNotInitialized))?;
        if !iam.Initialized() {
            return Err(from_code(ErrIAMNotInitialized)); // clients retry the 503 while the server comes up
        }
        match iam.CheckKey(&Ctx::background(), access_key).await {
            Ok((user, true)) => Ok(SecretKey::from(user.Credentials.SecretKey.clone())),
            // valid credentials of a disabled account answer differently from an unknown key
            Ok((user, false)) if user.Credentials.Status == auth::AccountOff => Err(from_code(ErrAccessKeyDisabled)),
            Ok(_) => Err(from_code(ErrInvalidAccessKeyID)),
            Err(_) => Err(from_code(ErrIAMNotInitialized)),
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
    async fn check(&self, cx: &mut S3AccessContext<'_>) -> S3Result<()> {
        let op = cx.s3_op().name().to_string();
        if op == "PostObject" {
            return Ok(()); // the form is signed by its fields: `post::post_object` identifies and authorizes the caller
        }
        let call: SharedCall = cx.extensions_mut().get::<SharedCall>().cloned().ok_or_else(|| from_code(ErrServerNotInitialized))?;
        let (bucket, key) = split(cx.s3_path());
        let prepared = prepare(&call, &op, (&bucket, &key));
        call.identify(&prepared, api_name(&op), &bucket);
        check_region(self.state, &prepared.shim, &op)?;
        let access_key = cx.credentials().map(|c| c.access_key.clone());
        let caller = identify(self.state, &prepared.ctx, &prepared.shim, access_key.as_deref()).await?;
        if op == "ListBuckets" && caller.cred.AccessKey.is_empty() {
            return Err(s3_error!(AccessDenied));
        }
        if op != "ListBuckets" && !SELF_AUTHORIZING.contains(&op.as_str()) {
            authorize(self.state, &prepared.ctx, &prepared.shim, &op).await?;
        }
        cx.extensions_mut().insert(caller);
        cx.extensions_mut().insert(prepared);
        Ok(())
    }
}

/// The context of the operation: the request info carries the API name of the old handlers, the request id and the target.
fn prepare(call: &Call, op: &str, target: (&str, &str)) -> Prepared {
    let ctx = new_ctx(api_name(op), target, &call.shim, Some(call.id.clone()));
    Prepared { ctx, shim: call.shim.clone(), head: call.head.clone(), state: call.state }
}

fn split(path: &S3Path) -> (String, String) {
    let bucket = path.get_bucket_name().unwrap_or_default().to_string();
    (bucket, path.get_object_key().unwrap_or_default().to_string())
}

/// The credentials of the access key (session token and claims are checked here), recorded in the request info.
pub(crate) async fn identify(state: &AppState, ctx: &Ctx, shim: &nh::Request, access_key: Option<&str>) -> S3Result<Caller> {
    let info = logger::GetReqInfo(ctx).ok_or_else(|| from_code(ErrServerNotInitialized))?;
    info.set_region(state.cfg.site.read().Region());
    let Some(ak) = access_key else {
        return Ok(Caller { cred: auth::Credentials::default(), owner: false });
    };
    let (cred, owner, err) = checkKeyValidWith(&AuthCtx::of(state), shim, ak).await;
    if err != ErrNone {
        return Err(from_code(err));
    }
    info.set_cred(cred.clone());
    info.set_owner(owner);
    Ok(Caller { cred, owner })
}

/// The plain action(s) of the operation: any of them allows it.
async fn authorize(state: &AppState, ctx: &Ctx, shim: &nh::Request, op: &str) -> S3Result<()> {
    let actions = actions_of(op);
    if actions.is_empty() {
        return Err(s3_error!(NotImplemented));
    }
    if let Some(info) = logger::GetReqInfo(ctx) {
        info.set_region(String::new()); // the location constraint belongs to CreateBucket alone
    }
    let auth = AuthCtx::of(state);
    let mut verdict = ErrAccessDenied;
    for action in actions {
        match authorizeRequestWith(&auth, ctx, shim, action).await {
            ErrNone => return Ok(()),
            denied => verdict = denied,
        }
    }
    Err(from_code(verdict))
}

/// The credential of a browser form (`x-amz-credential`) is in the region of the site as well.
pub(crate) fn check_form_region(state: &AppState, credential: &str) -> S3Result<()> {
    let region = state.cfg.site.read().Region();
    let verdict = parseCredentialHeader(&format!("Credential={credential}"), &region, serviceS3).1;
    if verdict == ErrAuthorizationHeaderMalformed { Err(from_code(verdict)) } else { Ok(()) }
}

/// The signing region must be the one of the site (an empty site region accepts any); ListBuckets and GetBucketLocation take
/// a signature of any region, as the clients that look the region up sign with a default.
fn check_region(state: &AppState, shim: &nh::Request, op: &str) -> S3Result<()> {
    let region = if matches!(op, "ListBuckets" | "GetBucketLocation") { String::new() } else { state.cfg.site.read().Region() };
    let verdict = if isRequestSignatureV4(shim) {
        parseSignV4(&shim.Header.Get(xhttp::Authorization), &region, serviceS3).1
    } else if isRequestPresignedSignatureV4(shim) {
        parsePreSignV4(&shim.Form, &region, serviceS3).1
    } else {
        ErrNone
    };
    if verdict == ErrAuthorizationHeaderMalformed { Err(from_code(verdict)) } else { Ok(()) }
}
