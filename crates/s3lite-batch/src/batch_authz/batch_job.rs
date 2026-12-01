use base64::Engine;
use crate::prelude::{Error, Result};
use crate::{
    AuthCtx, AuthTokenError, BATCH_SUBMITTER_ROOT, SESSION_POLICY_NAME_EXTRACTED,
    batch_unavailable,
};
use std::collections::HashMap;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use crate::internal::auth;
use crate::pkg::policy;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::pkg::policy::condition;
use crate::batch_authz::batch_job_submitter::BatchJobSubmitter;
use crate::batch_authz::constants::{BATCH_JOB_SUBMITTER_VERSION, BATCH_SUBMITTER_SERVICE, BATCH_SUBMITTER_TEMPORARY, BATCH_SUBMITTER_USER, ERR_BATCH_JOB_CHANGED, ERR_BATCH_JOB_INVALID};
use crate::batch_authz::batch_job_authz_error::BatchJobAuthzError;
use crate::batch_authz::batch_variables::{batch_conditions_need_variables, batch_statement_may_apply};
use crate::batch_authz::batch_authz_request::BatchAuthzRequest;

pub fn is_batch_job_authz_error(err: &Error) -> bool {
    err.chain().any(|cause| s3lite_errkit::find::<_, BatchJobAuthzError>(&cause).is_some())
}

pub fn batch_submitter_type(cred: &auth::Credentials) -> String {
    if cred.is_temp() {
        BATCH_SUBMITTER_TEMPORARY.to_string()
    } else if cred.is_service_account() {
        BATCH_SUBMITTER_SERVICE.to_string()
    } else {
        BATCH_SUBMITTER_USER.to_string()
    }
}

// batchSubmitterBinding is a fingerprint of one credential keyed with its own
// secret. It changes when the secret, the session token or the parent
// changes, and a new credential that reuses the access key does not have it.
pub fn batch_submitter_binding(typ: &str, cred: &auth::Credentials) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(cred.secret_key.as_bytes()).unwrap();
    for part in ["s3.lite batch-job submitter v1", typ, &cred.access_key, &cred.parent_user, &cred.session_token] {
        let n: [u8; 8] = (part.len() as u64).to_be_bytes();
        mac.update(&n);
        mac.update(part.as_bytes());
    }
    mac.finalize().into_bytes().to_vec()
}

// hmac.Equal
pub(crate) fn hmac_equal(expected: &[u8], bytes: &[u8]) -> bool {
    bool::from(expected.ct_eq(bytes))
}

// newBatchJobSubmitter binds the credential that authenticated a
// StartBatchJob request.
pub fn new_batch_job_submitter_with(auth: &AuthCtx<'_>, cred: &auth::Credentials) -> Result<BatchJobSubmitter> {
    let root = auth.iam.active_cred.read().clone();
    if cred.access_key.is_empty() {
        return Err((*ERR_BATCH_JOB_INVALID).clone().into());
    }
    if cred.access_key == root.access_key {
        return root_batch_job_submitter(cred, &root);
    }
    let (identity, found) = match auth.iam.iam_sys.identity_record(&cred.access_key) {
        Ok(record) => record,
        Err(error) => return Err(batch_unavailable("IAM identity lookup", Some(error)).unwrap()),
    };
    // The record must be the one the request was authenticated with.
    let recorded = &identity.credentials;
    if !found || recorded.parent_user != cred.parent_user ||
        !bool::from(recorded.secret_key.as_bytes().ct_eq(cred.secret_key.as_bytes())) ||
        !bool::from(recorded.session_token.as_bytes().ct_eq(cred.session_token.as_bytes())) {
        return Err((*ERR_BATCH_JOB_CHANGED).clone().into());
    }
    let typ = batch_submitter_type(recorded);
    Ok(BatchJobSubmitter {
        version: BATCH_JOB_SUBMITTER_VERSION,
        type_: typ.clone(),
        access_key: recorded.access_key.clone(),
        parent_user: recorded.parent_user.clone(),
        updated_at: identity.updated_at,
        revoked_before: identity.revoked_before,
        binding: batch_submitter_binding(&typ, recorded),
    })
}

// The submitter of the root credential: the request must have authenticated with the root secret.
fn root_batch_job_submitter(cred: &auth::Credentials, root: &auth::Credentials) -> Result<BatchJobSubmitter> {
    if !bool::from(cred.secret_key.as_bytes().ct_eq(root.secret_key.as_bytes())) {
        return Err((*ERR_BATCH_JOB_CHANGED).clone().into());
    }
    Ok(BatchJobSubmitter {
        version: BATCH_JOB_SUBMITTER_VERSION,
        type_: BATCH_SUBMITTER_ROOT.to_string(),
        access_key: root.access_key.clone(),
        binding: batch_submitter_binding(BATCH_SUBMITTER_ROOT, root),
        ..Default::default()
    })
}

// decodeBatchSessionPolicy decodes a session policy claim for evaluation.
// A request decodes it while verifying its token, except when an
// authorization plugin is configured; a batch job decodes it always, so the
// session policy also limits what the plugin allows.
pub fn decode_batch_session_policy(claims: &mut HashMap<String, serde_json::Value>) -> Result<()> {
    let sp = match claims.get(policy::SESSION_POLICY_NAME) {
        Some(sp) => sp.clone(),
        None => return Ok(()),
    };
    let claim_text = match sp.as_str() {
        Some(claim_text) => claim_text.to_string(),
        None => return Err(AuthTokenError::Authentication.into()),
    };
    let bytes = match base64::engine::general_purpose::STANDARD.decode(&claim_text) {
        Ok(bytes) => bytes,
        Err(_err) => return Err(AuthTokenError::Authentication.into()),
    };
    claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(String::from_utf8_lossy(&bytes).to_string()));
    Ok(())
}

pub fn batch_key_supplied(supplied: &HashMap<String, bool>, name: &str) -> bool {
    let mut name = name;
    if let Some(i) = name.find('/') {
        name = &name[..i];
    }
    if name.starts_with("jwt:") || name.starts_with("ldap:") {
        // Claims of the verified token, as a request has them.
        return true;
    }
    supplied.get(name).copied().unwrap_or(false)
}

// Is the condition key one that the object or the job supplies (a claim never stands for it)?
pub(super) fn is_job_condition_key(name: &str) -> bool {
    matches!(name, "versionid" | "prefix" | "authtype")
        || name.starts_with("existingobjecttag/") || name.starts_with("requestobjecttag")
        || name.starts_with("x-amz-") || name.starts_with("object-lock-")
}

// Drops, from the mapped and the session policy, the Allow statements that need request context the job does not have;
// the third value tells that the session policy lost one. A Deny that needs the context refuses the action.
pub(super) fn drop_context_dependent_statements(
    mapped: Option<policy::Policy>,
    session: Option<policy::Policy>,
    args: &policy::Args,
    request: &BatchAuthzRequest,
    denied: &BatchJobAuthzError,
) -> Result<(Option<policy::Policy>, Option<policy::Policy>, bool)> {
    let supplied = request.supplied_condition_keys();
    let (mapped, _, mapped_refuses) = batch_context_free(mapped, args, &supplied);
    let (session, session_narrowed, session_refuses) = if mapped_refuses { (session, false, false) } else { batch_context_free(session, args, &supplied) };
    if mapped_refuses || session_refuses {
        return Err(BatchJobAuthzError { reason: format!("{}: a policy statement depends on request context that a batch job does not have", denied.reason) }.into());
    }
    Ok((mapped, session, session_narrowed))
}

// batchContextFree returns pol without the Allow statements that may apply
// to args but need request context the job does not supply (see
// batchStatementNeedsRequest), and whether it dropped any. Such an Allow
// grants nothing to the job. It is dropped rather than evaluated, because
// evaluated without the context it could grant what a request would not:
// IfExists and Null conditions hold for an absent key. Dropping an Allow can
// only narrow the decision. Dropping a Deny that needs the context could
// allow what a request with that context would not, so refuse reports one,
// and the job refuses the action.
pub fn batch_context_free(pol: Option<policy::Policy>, args: &policy::Args, supplied: &HashMap<String, bool>) -> (Option<policy::Policy>, bool, bool) {
    let Some(pol) = pol else { return (None, false, false) };
    let mut dropped = false;
    let mut kept: Vec<policy::Statement> = Vec::new();
    for (i, state) in pol.statements.iter().enumerate() {
        if !batch_statement_needs_request(state, args, supplied) {
            if dropped {
                kept.push(state.clone());
            }
            continue;
        }
        if state.effect != policy::ALLOW {
            return (Some(pol), false, true);
        }
        if !dropped {
            kept = Vec::with_capacity(pol.statements.len() - 1);
            kept.extend_from_slice(&pol.statements[..i]);
            dropped = true;
        }
    }
    if !dropped {
        return (Some(pol), false, false);
    }
    // A new policy: pol's statement index refers to pol's own statements, and
    // pol may be a cached policy document.
    (Some(policy::Policy { id: pol.id.clone(), version: pol.version.clone(), statements: kept, ..Default::default() }), true, false)
}

pub fn batch_denied_reason(request: &BatchAuthzRequest) -> String {
    let mut resource = request.bucket.clone();
    if !request.object.is_empty() {
        resource = path_join(&[&request.bucket, &request.object]);
    }
    if !request.version_id.is_empty() {
        resource += &(" (versionId ".to_string() + &request.version_id + ")");
    }
    format!("the batch job submitter is not allowed {} on {}", request.action, resource)
}

// batchStatementNeedsRequest reports whether a statement may apply to args
// and depends on request context that the job does not supply: a condition
// key, or a policy variable in a resource or a condition value. Applying
// such a statement without its value could grant (Allow) or drop (Deny)
// what a request with that context would not (see batchContextFree).
//
// Resources are matched first and without conditions; a statement is taken
// to apply whenever it might. A statement whose resources rule args out
// does not apply, whatever its conditions need. One whose resources hold a
// variable the job does not supply might match, so it may apply.
pub fn batch_statement_needs_request(statement: &policy::Statement, args: &policy::Args, supplied: &HashMap<String, bool>) -> bool {
    if (!statement.actions.match_(args.action) && !statement.actions.is_blank()) || statement.not_actions.match_(args.action) {
        return false;
    }
    let resource_variable = [&statement.resources, &statement.not_resources]
        .into_iter()
        .flat_map(|resources| resources.iter())
        .any(|resource| batch_unsupplied_variable(&resource.pattern, supplied));
    if resource_variable {
        return true;
    }
    if !batch_statement_may_apply(statement, args) {
        return false;
    }
    if statement.conditions.key_list().iter().any(|key| !batch_key_supplied(supplied, &key.string())) {
        return true;
    }
    // Policy variables in condition values.
    !statement.conditions.is_empty() && serde_json::to_vec(&statement.conditions).map_or(true, |data| batch_conditions_need_variables(&data, supplied))
}

// batchUnsuppliedVariable follows Resource.Match: only CommonKeys are expanded,
// and an unsupported ${...} sequence (including its nested text) stays literal.
pub fn batch_unsupplied_variable(text: &str, supplied: &HashMap<String, bool>) -> bool {
    let mut text = text;
    loop {
        let Some(start) = text.find("${") else { return false };
        text = &text[start + 2..];
        let Some(end) = text.find('}') else { return false };
        if condition::COMMON_KEYS_MAP.get(&condition::KeyName::from(&text[..end])).copied().unwrap_or(false) && !batch_key_supplied(supplied, &text[..end]) {
            return true;
        }
        text = &text[end + 1..];
    }
}

// Does a value of a condition (BinaryEquals decoded as the policy evaluator does before substitution) hold a variable
// that the job does not supply?
pub(super) fn batch_condition_value_needs_variables(operator: &str, value: &condition::Value, supplied: &HashMap<String, bool>) -> bool {
    let Ok(mut text) = value.get_string() else { return true };
    if operator == "BinaryEquals" {
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&text) else { return true };
        text = String::from_utf8_lossy(&decoded).to_string();
    }
    condition::COMMON_KEYS.iter().any(|key| text.contains(&key.var_name()) && !batch_key_supplied(supplied, &key.to_string()))
}

#[cfg(test)]
#[path = "batch_job_tests.rs"]
mod batch_job_tests;
