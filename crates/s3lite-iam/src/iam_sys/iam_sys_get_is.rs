use crate::*;
use crate::prelude::*;
use crate::internal::{arn, auth};
use s3lite_types::reloc::iam::UsersSysType;
use crate::pkg::policy;
use crate::iam_sys::iam_sys::IAMSys;
use std::future::Future;

impl IAMSys {
    // GetCombinedPolicy returns a combined policy combining all policies
    pub async fn get_combined_policy(&self, policies: &[String]) -> Result<policy::Policy> {
        let (_, combined) = self.store().merge_all_policies(&policies.join(",")).await?;
        Ok(combined)
    }

    // doesPolicyAllow - checks if the given policy allows the passed action with given args. This is rarely needed.
    // Notice there is no account name involved, so this is a dangerous function.
    pub async fn does_policy_allow(&self, policy: &str, args: policy::Args) -> bool {
        self.combined_policy_allows(&[policy.to_string()], &args).await
    }

    // Whether the combination of the named policies allows the request; a failure to combine them is logged and denies.
    pub(super) async fn combined_policy_allows(&self, policies: &[String], args: &policy::Args) -> bool {
        // Policies were found, evaluate all of them.
        match self.get_combined_policy(policies).await {
            Ok(combined) => combined.is_allowed(args),
            Err(error) => {
                iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                false
            }
        }
    }

    // IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub async fn is_allowed(&self, args: policy::Args) -> bool {
        let plugin = self.auth.authz_plugin();
        let decision = plugin.as_ref().map(|plugin| plugin.is_allowed(args.clone()));
        self.is_allowed_with_plugin(args, decision).await
    }

    async fn is_allowed_with_plugin(
        &self,
        args: policy::Args,
        decision: Option<impl Future<Output = Result<bool>>>,
    ) -> bool {
        // If opa is configured, use OPA always.
        if let Some(decision) = decision {
            return match decision.await {
                Ok(allowed) => allowed,
                Err(error) => {
                    auth_z_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                    false
                }
            };
        }
        self.is_allowed_locally(args).await
    }

    // isAllowedLocally evaluates args with the local policies only, as IsAllowed
    // does when no authorization plugin is configured.
    pub async fn is_allowed_locally(&self, args: policy::Args) -> bool {
        // Policies don't apply to the owner.
        if args.is_owner {
            return true;
        }

        // The credential decides which kind of policy evaluation applies: a temporary one, a service account, or a regular user.
        let Ok((user, true)) = self.initialized_store().map(|store| store.get_user(&args.account_name)) else {
            return false;
        };
        let credentials = user.credentials;
        if credentials.is_temp() {
            return self.is_allowed_sts(args, &credentials.parent_user).await;
        }
        if credentials.is_service_account() {
            return self.is_allowed_service_account(args, &credentials.parent_user).await;
        }

        // Continue with the assumption of a regular user
        let Ok(policies) = self.policy_db_get(&args.account_name, &args.groups).await else {
            return false;
        };

        if policies.is_empty() {
            // No policy found.
            return false;
        }

        self.combined_policy_allows(&policies, &args).await
    }

    // SetUsersSysType - sets the users system type, regular or LDAP.
    pub fn set_users_sys_type(&self, users_sys_type: UsersSysType) {
        *self.users_sys_type.write() = users_sys_type;
    }

    // GetUsersSysType - returns the users system type for this IAM
    pub fn get_users_sys_type(&self) -> UsersSysType {
        self.users_sys_type.read().clone()
    }

    // iamPolicyClaimNameOpenID - the name of the JWT claim that carries the policy names of an OpenID session.
    pub fn iam_policy_claim_name_open_id(&self) -> String {
        self.open_id_config.read().get_iam_policy_claim_name()
    }
}

#[cfg(test)]
mod authz_tests;
#[cfg(test)]
mod policy_names_tests;

impl IAMSys {
    // The names of the policies of the credential, as the mappings known to `loader` say; none when they cannot be determined.
    async fn credential_policy_names(&self, loader: &dyn IamMappingLoader, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
        let name = if derived { &cred.parent_user } else { &cred.access_key };
        let store = self.store();
        let cache = store.rlock();
        let role_arn = (policy::Args { claims: cred.claims.clone(), ..Default::default() }).get_role_arn();
        if *name == self.auth.active_cred().read().access_key {
            return Some(Vec::new());
        }
        if derived && !role_arn.is_empty() {
            let parsed = arn::parse_text(&role_arn).ok()?;
            return Some(new_mapped_policy(&self.roles_map.read().get(&parsed).cloned().unwrap_or_default()).to_slice());
        }
        let (mut names, _) = cache.policy_db_get(loader, name, false, false).await.ok()?;
        let groups = cache.policy_db_get_groups(loader, !names.is_empty(), &cred.groups).await.ok()?;
        names.extend(groups);
        if derived && names.is_empty() {
            let (claims, _) = policy::get_policies_from_claims(&cred.claims, &self.iam_policy_claim_name_open_id());
            names = claims.to_slice();
        }
        Some(names)
    }

    // The names of the policies that apply to the credential; none when they cannot be determined.
    pub(super) async fn explicit_deny_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
        self.credential_policy_names(&*self.store(), cred, derived).await
    }

    pub async fn policy_sets_for_explicit_deny(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        let derived = cred.is_temp() || cred.is_service_account();
        let Some(mut names) = self.explicit_deny_policy_names(cred, derived).await else {
            return Vec::new();
        };

        let mut sets: Vec<Vec<policy::Policy>> = vec![Vec::new()];
        names.sort();
        names.dedup();
        if !names.is_empty()
            && let Ok((available, merged)) = self.store().merge_all_policies(&names.join(",")).await
                && !available.is_empty() {
                    sets[0].push(merged);
                }
        if let Some(session_policy) = session_policy_of(cred, derived) {
            sets.push(vec![session_policy]);
        }
        sets
    }
}

impl IAMSys {
    // The names of the policies of the credential in the cache; none when the cache cannot say.
    pub(super) async fn unread_tag_policy_names(&self, cred: &auth::Credentials, derived: bool) -> Option<Vec<String>> {
        self.credential_policy_names(&UnreadTagMappings { iam_store_sys: self.store() }, cred, derived).await
    }

    // unreadTagPolicySets selects only this credential's cached policies. Base
    // and session policies remain separate because both must allow the request.
    // This only supplies candidates, so identity, claims and policy validity are
    // left to the normal authorization on each candidate.
    pub async fn unread_tag_policy_sets(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        let derived = cred.is_temp() || cred.is_service_account();
        let Some(mut names) = self.unread_tag_policy_names(cred, derived).await else {
            return Vec::new();
        };

        let mut sets: Vec<Vec<policy::Policy>> = vec![Vec::new()];
        names.sort();
        names.dedup();
        let store = self.store();
        let cache = store.rlock();
        for name in names.iter() {
            if let Some(doc) = cache.iam_policy_docs_map.get(name) {
                sets[0].push(doc.policy.clone());
            }
        }
        if let Some(session_policy) = session_policy_of(cred, derived) {
            sets.push(vec![session_policy]);
        }
        sets
    }
}

impl IAMSys {
    // identityRecord returns the stored identity of a non-root access key.
    pub fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        let (identity, ok) = self.store().get_user(access_key);
        Ok((identity, ok))
    }
}
