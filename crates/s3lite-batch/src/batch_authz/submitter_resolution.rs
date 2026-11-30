use crate::prelude::{Error, Result};
use crate::{
    AuthCtx, BATCH_SUBMITTER_ROOT, BatchJobPrincipal, PeerError, SITE_REPLICATOR_SVC_ACC,
    TokenKeyError, UserIdentity, batch_iam_ready, batch_unavailable, extract_jwt_claims,
};
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use crate::internal::auth;
use crate::pkg::policy;
use crate::batch_authz::batch_job_submitter::BatchJobSubmitter;
use crate::batch_authz::constants::{BATCH_JOB_SUBMITTER_VERSION, BATCH_SUBMITTER_SERVICE, BATCH_SUBMITTER_TEMPORARY, BATCH_SUBMITTER_USER, ERR_BATCH_JOB_CHANGED, ERR_BATCH_JOB_INVALID, ERR_BATCH_JOB_RESUBMIT};
use crate::batch_authz::batch_job_authz_error::BatchJobAuthzError;
use crate::batch_authz::batch_job::{batch_submitter_binding, batch_submitter_type, decode_batch_session_policy, hmac_equal};

//msgp:ignore batchJobPrincipal batchAuthzRequest

// Resolves the identity a batch job was submitted with against the current IAM state.
pub(super) struct SubmitterResolution<'a> {
    pub(super) auth: AuthCtx<'static>,
    pub(super) ctx: Ctx,
    pub(super) submitter: &'a BatchJobSubmitter,
    pub(super) root: auth::Credentials,
}

impl SubmitterResolution<'_> {
pub(super) fn resubmit() -> Error {
        (*ERR_BATCH_JOB_RESUBMIT).clone().into()
    }

fn changed() -> Error {
        (*ERR_BATCH_JOB_CHANGED).clone().into()
    }

fn invalid() -> Error {
        (*ERR_BATCH_JOB_INVALID).clone().into()
    }

pub(super) async fn resolve(self) -> Result<BatchJobPrincipal> {
        let submitter = self.submitter;
        if submitter.version != BATCH_JOB_SUBMITTER_VERSION {
            return Err(BatchJobAuthzError { reason: format!("unsupported batch job submitter version {}; submit the job again", submitter.version) }.into());
        }
        if !batch_iam_ready(self.auth.iam) {
            return Err(batch_unavailable("IAM is not initialized", Some(PeerError::ServerNotInitialized.into())).unwrap());
        }
        if submitter.type_ == BATCH_SUBMITTER_ROOT {
            return self.resolve_root();
        }
        if !matches!(submitter.type_.as_str(), BATCH_SUBMITTER_USER | BATCH_SUBMITTER_TEMPORARY | BATCH_SUBMITTER_SERVICE) {
            return Err(Self::resubmit());
        }
        if submitter.access_key == self.root.access_key {
            return Err(Self::changed());
        }
        let identity = self.load_active_identity().await?;
        let cred = identity.credentials.clone();
        let typ = batch_submitter_type(&cred);
        self.verify_binding(&typ, &cred, &identity)?;
        self.principal_of(&typ, &cred, &identity)
    }

// The identity record of the submitter's access key; an error when the credential is deleted, disabled, expired or
    // revoked, or when IAM cannot say.
    async fn load_active_identity(&self) -> Result<UserIdentity> {
        let (identity, active) = match self.auth.iam.iam_sys.check_key(&self.ctx, &self.submitter.access_key).await {
            Ok(found) => found,
            Err(error) => return Err(batch_unavailable("IAM credential lookup", Some(error)).unwrap()),
        };
        if !active {
            return Err(Self::invalid());
        }
        Ok(identity)
    }

// The principal of a verified credential: its claims (for a derived credential) and whether it acts as the owner.
    fn principal_of(&self, typ: &str, cred: &auth::Credentials, identity: &UserIdentity) -> Result<BatchJobPrincipal> {
        let mut principal = BatchJobPrincipal {
            ctx: Some(self.ctx.clone()),
            auth: Some(self.auth),
            typ: typ.to_string(),
            access_key: cred.access_key.clone(),
            parent_user: cred.parent_user.clone(),
            groups: cred.groups.clone(),
            claims: HashMap::new(),
            temp: cred.is_temp(),
            service: !cred.is_temp() && cred.is_service_account(),
            owner: false,
        };
        if typ != BATCH_SUBMITTER_USER {
            principal.claims = self.token_claims(identity)?;
        }
        principal.owner = cred.parent_user == self.root.access_key && cred.access_key != SITE_REPLICATOR_SVC_ACC;
        if principal.owner && !self.auth.host.api.snapshot().permit_root_access() {
            return Err(Self::invalid());
        }
        if principal.claims.contains_key(policy::SESSION_POLICY_NAME) {
            principal.owner = false;
        }
        Ok(principal)
    }

// The root credential: it must still be the one that was bound, and root access must be permitted.
    fn resolve_root(self) -> Result<BatchJobPrincipal> {
        let binding = batch_submitter_binding(BATCH_SUBMITTER_ROOT, &self.root);
        if self.submitter.access_key != self.root.access_key || !hmac_equal(&self.submitter.binding, &binding) {
            return Err(Self::changed());
        }
        if !self.auth.host.api.snapshot().permit_root_access() {
            return Err(Self::invalid());
        }
        Ok(BatchJobPrincipal { ctx: Some(self.ctx), auth: Some(self.auth), typ: BATCH_SUBMITTER_ROOT.to_string(), access_key: self.root.access_key.clone(), owner: true, ..Default::default() })
    }

// The binding covers the secret, the session token and the parent, so a
    // rotated or reissued credential does not match it. The rest of the
    // identity record (UpdatedAt) changes with edits that keep the
    // credential and is not compared; what those edits decide, status,
    // expiry, groups and policies, is evaluated by the caller and per action.
    fn verify_binding(&self, typ: &str, cred: &auth::Credentials, identity: &UserIdentity) -> Result<()> {
        let submitter = self.submitter;
        if typ != submitter.type_ || cred.parent_user != submitter.parent_user ||
            identity.revoked_before != submitter.revoked_before ||
            !hmac_equal(&submitter.binding, &batch_submitter_binding(typ, cred)) {
            return Err(Self::changed());
        }
        Ok(())
    }

// The claims of the credential's token, verified as a request would, with the current signing keys; the session
    // policy claim is decoded.
    fn token_claims(&self, identity: &UserIdentity) -> Result<HashMap<String, serde_json::Value>> {
        let jwt_claims = match extract_jwt_claims(&self.auth, identity) {
            Ok(claims) => claims,
            Err(error) if s3lite_errkit::has(&error, &TokenKeyError::SigningKeyUnavailable) => {
                return Err(batch_unavailable("token signing key", Some(error)).unwrap());
            }
            Err(_) => return Err(Self::invalid()),
        };
        let mut claims: HashMap<String, serde_json::Value> = jwt_claims.map().into_iter().collect();
        decode_batch_session_policy(&mut claims).map_err(|_| Self::invalid())?;
        Ok(claims)
    }
}

#[cfg(test)]
#[path = "submitter_resolution_tests.rs"]
mod submitter_resolution_tests;
