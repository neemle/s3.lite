use crate::batch_policy_port::IamBatchSlots;
use crate::prelude::Result;
use crate::{
    AuthCtx, AuthTokenError, BatchJobPrincipal, BatchPolicySnapshotHandle,
    INHERITED_POLICY_TYPE, IamError, PARENT_CLAIM, batch_unavailable, iam_policy_claim_name_sa,
    is_allowed_by_session_policy, is_allowed_by_session_policy_for_service_account, utc_now,
};
use std::collections::HashMap;
use crate::pkg::policy;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::s3_client::pkg::tags;
use crate::batch_authz::constants::BATCH_AUTHZ_MARKER;
use crate::batch_authz::batch_job_authz_error::BatchJobAuthzError;
use crate::batch_authz::batch_job::{batch_denied_reason, drop_context_dependent_statements, is_job_condition_key};
use crate::batch_authz::batch_authz_request::BatchAuthzRequest;

// The answer of the authorization management plugin. The future is boxed at the seam so the decision
// path has one instantiation, whatever the plugin builds: the plugin is a port, and its answer is what
// the code below waits for.
type PluginDecision<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool>> + Send + 'a>>;

impl BatchJobPrincipal {
// authCtx is what this principal is evaluated against.
    pub fn auth_ctx(&self) -> AuthCtx<'static> {
        self.auth.expect("a batch principal is built with the auth context it is evaluated against")
    }

// The values of the principal's identity and the time, then its claims over them, as a request has them (an LDAP
    // session's short username replaces its parent DN).
    fn identity_values(&self) -> HashMap<String, Vec<String>> {
        let now = utc_now();
        let username = if self.temp || self.service { self.parent_user.clone() } else { self.access_key.clone() };
        let principal_type = if username == self.auth_ctx().iam.active_cred.read().access_key {
            "Account"
        } else if !self.claims.is_empty() {
            "AssumedRole"
        } else {
            "User"
        };
        let mut values: HashMap<String, Vec<String>> = HashMap::new();
        values.insert("CurrentTime".to_string(), vec![now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)]);
        values.insert("EpochTime".to_string(), vec![now.timestamp().to_string()]);
        values.insert("principaltype".to_string(), vec![principal_type.to_string()]);
        values.insert("userid".to_string(), vec![username.clone()]);
        values.insert("username".to_string(), vec![username]);
        for (name, claim) in self.claims.iter() {
            if let Some(text) = claim.as_str() {
                values.insert(name.strip_prefix("ldap").unwrap_or(name).to_lowercase(), vec![text.to_string()]);
            }
        }
        values
    }

// The groups of the claims (a list of strings) or, without those, the groups of the principal.
    fn insert_group_values(&self, values: &mut HashMap<String, Vec<String>>) {
        let claim_groups: Vec<String> = self.claims.get("groups")
            .and_then(|claim| claim.as_array())
            .map(|groups| groups.iter().filter_map(|group| group.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        if !claim_groups.is_empty() {
            values.insert("groups".to_string(), claim_groups);
        }
        if !values.contains_key("groups") && !self.groups.is_empty() {
            values.insert("groups".to_string(), self.groups.clone());
        }
    }

// conditionValues are the values a request with the same identity would
    // carry, without any value taken from the request itself.
    pub fn condition_values(&self, request: &BatchAuthzRequest) -> HashMap<String, Vec<String>> {
        let mut values = self.identity_values();
        // No claim stands for a value of the object or of the job, which
        // follow and always win.
        values.retain(|name, _| !is_job_condition_key(name));
        // For an authorization plugin: this is a batch job, not a request.
        values.insert("authType".to_string(), vec![BATCH_AUTHZ_MARKER.to_string()]);
        if !request.version_id.is_empty() {
            values.insert("versionid".to_string(), vec![request.version_id.clone()]);
        }
        if !request.tags.is_empty()
            && let Ok(object_tags) = tags::parse_object_tags(&request.tags) {
                for (tag_key, tag_value) in object_tags.to_map().iter() {
                    values.insert(path_join(&["ExistingObjectTag", tag_key]), vec![tag_value.clone()]);
                }
            }
        values.extend(request.values.iter().map(|(name, supplied)| (name.clone(), supplied.clone())));
        self.insert_group_values(&mut values);
        values
    }

// authorize evaluates one action of the job as its submitter.
    pub async fn authorize(&self, request: BatchAuthzRequest) -> Result<()> {
        let args = policy::Args {
            account_name: self.access_key.clone(),
            groups: self.groups.clone(),
            action: request.action,
            bucket_name: request.bucket.clone(),
            object_name: request.object.clone(),
            condition_values: self.condition_values(&request),
            is_owner: self.owner,
            claims: self.claims.clone(),
            ..Default::default()
        };
        self.authorize_args(args, Some(&request)).await
    }

// The mapped and the session policy of the principal; an error that says the principal has no policy is a denial.
    async fn local_policies_or_denial(&self, args: &policy::Args, use_mapped: bool, snapshot: Option<&dyn BatchPolicySnapshotHandle>, denied: &BatchJobAuthzError) -> Result<(Option<policy::Policy>, Option<policy::Policy>)> {
        let err = match self.auth_ctx().iam.batch_policies().batch_local_policies(self, args, use_mapped, snapshot).await {
            Ok(policies) => return Ok(policies),
            Err(err) => err,
        };
        let no_policy_texts = [IamError::NoSuchPolicy.to_string(), AuthTokenError::Authentication.to_string(), IamError::NoSuchUser.to_string(), IamError::NoSuchGroup.to_string()];
        if err.chain().any(|cause| no_policy_texts.contains(&cause.to_string())) {
            return Err(denied.clone().into());
        }
        Err(batch_unavailable("IAM policy lookup", Some(err)).unwrap())
    }

// Is the action denied by the session policy? `narrowed`: the session policy lost an Allow, so the narrowed policy
    // decides in its place.
    fn session_denies(&self, args: &policy::Args, session: &Option<policy::Policy>, narrowed: bool) -> bool {
        let (has, mut allowed) = self.session_policy_decision(args);
        if has && allowed && narrowed {
            // As sessionPolicyDecision evaluates it, without its dropped
            // Allows. This can only turn an allow into a deny.
            let mut session_args = args.clone();
            session_args.is_owner = false;
            session_args.deny_only = false;
            allowed = session.as_ref().unwrap().is_allowed(&session_args);
        }
        has && !allowed
    }

// A service account must carry its parent and a policy claim.
    fn service_claims_valid(&self) -> bool {
        self.claims.get(PARENT_CLAIM).and_then(|claim| claim.as_str()) == Some(self.parent_user.as_str())
            && self.claims.get(&iam_policy_claim_name_sa()).and_then(|claim| claim.as_str()).is_some()
    }

// authorizeArgs uses the same policy snapshot for request-context checks and
    // the decision. No boolean IAM evaluator re-reads and silently drops policies.
    pub async fn authorize_args(&self, args: policy::Args, request: Option<&BatchAuthzRequest>) -> Result<()> {
        let plugin = self.auth_ctx().iam.authz_plugin();
        let decision = plugin.as_ref().map(|plugin| Box::pin(plugin.is_allowed(args.clone())) as PluginDecision<'_>);
        self.authorize_args_with_plugin(args, request, decision).await
    }

    // The same decision with the call to the authorization plugin handed in as a pending future: it is asked exactly
    // where it is asked today, and its answer is the whole of what the plugin can change about the decision.
    async fn authorize_args_with_plugin(&self, args: policy::Args, request: Option<&BatchAuthzRequest>, plugin: Option<PluginDecision<'_>>) -> Result<()> {
        let denied = BatchJobAuthzError { reason: request.map_or_else(|| format!("the batch job submitter is not allowed {}", args.action), batch_denied_reason) };
        let auth = self.auth_ctx();
        let snapshot = if plugin.is_none() && !args.is_owner { Some(auth.iam.batch_policies().batch_snapshot(&self.ctx).await) } else { None };
        let (mapped, session) = self.local_policies_or_denial(&args, plugin.is_none(), snapshot.as_deref(), &denied).await?;
        let (mapped, session, session_narrowed) = match request {
            Some(request) => drop_context_dependent_statements(mapped, session, &args, request, &denied)?,
            None => (mapped, session, false),
        };
        if let Some(plugin) = plugin {
            let allowed = plugin.await.map_err(|err| batch_unavailable("authorization plugin", Some(err)).unwrap())?;
            // The plugin does not see a session policy; it only limits further.
            if !allowed || self.session_denies(&args, &session, session_narrowed) {
                return Err(denied.into());
            }
            return Ok(());
        }
        if args.is_owner {
            return Ok(());
        }
        if (self.service && !self.service_claims_valid()) || self.session_denies(&args, &session, session_narrowed) {
            return Err(denied.into());
        }
        if self.mapped_policy_allows(args, mapped.as_ref()) {
            return Ok(());
        }
        Err(denied.into())
    }

// Do the mapped policies allow the action? A credential derived from the owner needs none.
    fn mapped_policy_allows(&self, mut args: policy::Args, mapped: Option<&policy::Policy>) -> bool {
        let owner_derived = (self.temp || self.service) && self.parent_user == self.auth_ctx().iam.active_cred.read().access_key;
        if owner_derived {
            return true;
        }
        if self.service {
            args.account_name = self.parent_user.clone();
        }
        mapped.is_some_and(|policy| policy.is_allowed(&args))
    }

// sessionPolicyDecision evaluates the session policy the way IsAllowed would
    // for this credential.
    pub(crate) fn session_policy_decision(&self, args: &policy::Args) -> (bool, bool) {
        if self.temp {
            return is_allowed_by_session_policy(args);
        } else if self.service {
            if self.claims.get(&iam_policy_claim_name_sa()).and_then(|claim| claim.as_str()) == Some(INHERITED_POLICY_TYPE) {
                return (false, false);
            }
            return is_allowed_by_session_policy_for_service_account(args);
        }
        (false, false)
    }
}

#[cfg(test)]
#[path = "batch_job_principal_impls_tests.rs"]
mod batch_job_principal_impls_tests;
