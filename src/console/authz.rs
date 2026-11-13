//! Authorization of console requests: admin actions and the S3 actions behind bucket/object routes are
//! evaluated against the policies of the session identity through the `IamBackend` port.
use super::backend::BackendError;
use super::iam_port::{Access, Identity};
use super::router::{Call, ConsoleApp};

const ACCESS_DENIED: &str = "Access Denied.";

/// require fails with 403 unless the identity may perform the action.
pub async fn require(app: &ConsoleApp, who: &Identity, access: &Access<'_>) -> Result<(), BackendError> {
    if app.iam.allowed(who, access).await {
        return Ok(());
    }
    Err(BackendError::new(403, ACCESS_DENIED))
}

/// require_admin is `require` for an admin/kms action.
pub async fn require_admin(app: &ConsoleApp, who: &Identity, action: &str) -> Result<(), BackendError> {
    require(app, who, &Access::admin(action)).await
}

/// bucket_action maps a bucket route to the action it needs; the object comes from the `prefix` query.
fn bucket_action(method: &str, s: &[&str]) -> Option<&'static str> {
    match (method, s) {
        ("GET", ["buckets", _]) => Some("s3:ListBucket"),
        ("DELETE", ["buckets", _]) => Some("s3:DeleteBucket"),
        ("GET", ["buckets", _, "versioning"]) => Some("s3:GetBucketVersioning"),
        ("GET", ["buckets", _, "object-locking"]) => Some("s3:GetBucketObjectLockConfiguration"),
        ("GET", ["buckets", _, "quota"]) => Some("admin:GetBucketQuota"),
        ("GET", ["buckets", _, "objects"]) => Some("s3:ListBucket"),
        ("DELETE", ["buckets", _, "objects"]) => Some("s3:DeleteObject"),
        ("POST", ["buckets", _, "objects", "upload"]) => Some("s3:PutObject"),
        ("GET", ["buckets", _, "objects", "download"]) => Some("s3:GetObject"),
        ("GET", ["buckets", _, "objects", "metadata"]) => Some("s3:GetObject"),
        _ => None,
    }
}

/// guard_bucket_route authorizes the bucket and object routes that name their resource in the path/query;
/// routes naming it in the body (`POST /buckets`, `delete-objects`) are checked by their handlers.
pub async fn guard_bucket_route(app: &ConsoleApp, who: &Identity, call: &Call, s: &[&str]) -> Result<(), BackendError> {
    let Some(action) = bucket_action(call.method.as_str(), s) else {
        return Ok(());
    };
    let bucket = s.get(1).copied().unwrap_or("");
    let object = call.q("prefix");
    require(app, who, &Access::s3(action, bucket, &object)).await
}

/// require_any succeeds when the identity may perform at least one of the admin actions.
pub async fn require_any(app: &ConsoleApp, who: &Identity, actions: &[&str]) -> Result<(), BackendError> {
    for action in actions {
        if app.iam.allowed(who, &Access::admin(action)).await {
            return Ok(());
        }
    }
    Err(BackendError::new(403, ACCESS_DENIED))
}
