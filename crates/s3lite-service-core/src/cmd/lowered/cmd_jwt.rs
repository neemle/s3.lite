//! Items lowered out of `cmd/jwt` so that the crates form a DAG (services split, phase A).

use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;
use s3lite_auth::auth;
use s3lite_auth::jwt as xjwt;
use s3lite_policy::domain::policy;

pub const JWT_ALGORITHM: &str = "Bearer";

// newCachedAuthToken returns the cached token.
pub fn new_cached_auth_token(iam: &'static IamState) -> Box<dyn Fn() -> String + Send + Sync> {
    Box::new(|| iam.node_auth_token.read().clone())
}
