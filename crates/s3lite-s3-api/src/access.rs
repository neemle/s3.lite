//! The hooks of our IAM: the secret key of an access key (`S3Auth`, s3s verifies the signature with it) and the
//! authorization of the operation (`S3Access`: session token, IAM and bucket policy through the existing functions).
use s3lite_types::reloc::api_errors::{ErrNone, ErrServerNotInitialized};
use crate::ctx::{new_ctx, shim_request, Prepared, RequestId};
use crate::errors::from_code;
use s3lite_ctx::Ctx;
use s3lite_http::internal::http::RemoteAddr;
use s3lite_services::cmd::{app, AppState, authorizeRequestWith, checkKeyValidWith, AuthCtx};
use s3lite_services::internal::{auth, logger};
use s3lite_services::pkg::policy;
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

pub(crate) struct IamAuth;

#[async_trait::async_trait]
impl S3Auth for IamAuth {
    async fn get_secret_key(&self, access_key: &str) -> S3Result<SecretKey> {
        let state = app();
        let root = state.iam.active_cred.read().clone();
        if root.AccessKey == access_key {
            return Ok(SecretKey::from(root.SecretKey));
        }
        let iam = state.iam.iam_sys.read().clone().ok_or_else(|| from_code(ErrServerNotInitialized))?;
        match iam.CheckKey(&Ctx::background(), access_key).await {
            Ok((user, true)) => Ok(SecretKey::from(user.Credentials.SecretKey.clone())),
            _ => Err(s3_error!(InvalidAccessKeyId)),
        }
    }
}

/// Operations that authorize inside, at the point the old handler did (request tags of the write, existing tags, versioned
/// actions, the answer for an anonymous caller that depends on whether the key exists ...): the access hook only
/// identifies the caller for them. Each lane adds its operations here.
const SELF_AUTHORIZING: [&str; 15] = [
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

pub(crate) struct IamAccess;

#[async_trait::async_trait]
impl S3Access for IamAccess {
    async fn check(&self, cx: &mut S3AccessContext<'_>) -> S3Result<()> {
        let op = cx.s3_op().name().to_string();
        let op = op.as_str();
        if op == "PostObject" {
            return Ok(()); // the form is signed by its fields: `post::post_object` identifies and authorizes the caller
        }
        let (bucket, key) = split(cx.s3_path());
        let remote = cx.extensions_mut().get::<RemoteAddr>().map(|r| r.0.clone()).unwrap_or_default();
        let id = cx.extensions_mut().get::<RequestId>().map(|r| r.0.clone());
        let shim = shim_request(cx.method(), cx.uri(), cx.headers(), &remote);
        let ctx = new_ctx(op, (&bucket, &key), &shim, id);
        let access_key = cx.credentials().map(|c| c.access_key.clone());
        let state = app();
        let caller = identify(state, &ctx, &shim, access_key.as_deref()).await?;
        if op == "ListBuckets" && caller.cred.AccessKey.is_empty() {
            return Err(s3_error!(AccessDenied));
        }
        if op != "ListBuckets" && !SELF_AUTHORIZING.contains(&op) {
            authorize(state, &ctx, &shim, op).await?;
        }
        cx.extensions_mut().insert(caller);
        cx.extensions_mut().insert(Prepared { ctx, shim, state });
        Ok(())
    }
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

async fn authorize(state: &AppState, ctx: &Ctx, shim: &nh::Request, op: &str) -> S3Result<()> {
    let Some(action) = action_of(op, &shim.Form.Get("versionId")) else {
        return Err(s3_error!(NotImplemented));
    };
    match authorizeRequestWith(&AuthCtx::of(state), ctx, shim, action).await {
        e if e == ErrNone => Ok(()),
        e => Err(from_code(e)),
    }
}

fn action_of(op: &str, _version_id: &str) -> Option<policy::Action> {
    Some(match op {
        "CreateBucket" => policy::CreateBucketAction,
        "DeleteBucket" => policy::DeleteBucketAction,
        "HeadBucket" | "ListObjects" | "ListObjectsV2" => policy::ListBucketAction,
        "PutObject" | "CreateMultipartUpload" | "UploadPart" | "UploadPartCopy" | "CompleteMultipartUpload" => policy::PutObjectAction,
        "RestoreObject" => policy::RestoreObjectAction,
        "GetObjectRetention" => policy::GetObjectRetentionAction,
        "GetObjectLegalHold" => policy::GetObjectLegalHoldAction,
        "PutObjectLegalHold" => policy::PutObjectLegalHoldAction,
        "AbortMultipartUpload" => policy::AbortMultipartUploadAction,
        "ListParts" => policy::ListMultipartUploadPartsAction,
        "ListMultipartUploads" => policy::ListBucketMultipartUploadsAction,
        _ => return crate::cfg_access::action_of(op),
    })
}
