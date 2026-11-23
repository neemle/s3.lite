//! The principal a batch job runs as and the session policy it carries (the IAM crate asks for them).
#![warn(unused_must_use)]
use super::*;
use std::time::Duration;
use crate::s3_client::pkg::tags;
use crate::pkg::policy::condition;
use parking_lot::Mutex as PMutex;
use s3lite_time::Timestamp;
use crate::prelude::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use crate::s3_client as s3c;
use s3lite_rt::supervisor::spawn_supervised;
use std::collections::HashMap;
use hmac::{Hmac, Mac};
use std::sync::LazyLock;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use crate::internal::auth;
use crate::pkg::policy;

// batchJobPrincipal is a submitter resolved against current IAM state.
#[derive(Clone, Default)]
pub struct BatchJobPrincipal {
    pub ctx: Option<Ctx>,
    // What the evaluation reads (IAM, configuration); set by the submitter that resolves the principal.
    pub auth: Option<AuthCtx<'static>>,
    pub typ: String,
    pub access_key: String,
    pub parent_user: String,
    pub groups: Vec<String>,
    pub claims: HashMap<String, serde_json::Value>,
    pub owner: bool,
    pub temp: bool,    // evaluated as a temporary credential
    pub service: bool, // evaluated as a service account
}

// Submitter types. A credential is classified in the order IsAllowed
// evaluates it.
pub const BATCH_SUBMITTER_ROOT: &str = "root";

// batchIAMLoadTimeout bounds one storage read of a lazy IAM load during
// batch authorization, as MergePolicies bounds a policy document load.
pub const BATCH_IAM_LOAD_TIMEOUT: Duration = Duration::from_secs(5);

// The session policy that the principal's claims carry, decoded; none without one.
pub fn batch_session_policy(principal: &BatchJobPrincipal) -> Result<Option<policy::Policy>> {
    let Some(claim) = principal.claims.get(&*SESSION_POLICY_NAME_EXTRACTED) else {
        return Ok(None);
    };
    let Some(text) = claim.as_str() else {
        return Err(AuthTokenError::Authentication.into());
    };
    Ok(Some(policy::parse_config(&mut std::io::Cursor::new(text.as_bytes()))?))
}
