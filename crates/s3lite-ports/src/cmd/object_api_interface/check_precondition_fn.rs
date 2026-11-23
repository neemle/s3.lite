use s3lite_types::cmd::ObjectInfo;
use std::sync::Arc;
use futures::future::BoxFuture;

// msgp:ignore ObjectOptions TransitionOptions DeleteBucketOptions

// CheckPreconditionFn resolves to true if precondition check failed. It is async because evaluating a
// precondition may need to await IAM/KMS lookups (authorization, ETag decryption).
pub type CheckPreconditionFn = Arc<dyn Fn(ObjectInfo) -> BoxFuture<'static, bool> + Send + Sync>;
