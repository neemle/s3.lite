use crate::*;
use crate::prelude::*;
use crate::internal::arn;
use crate::pkg::policy;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::parent_claim_matches;

impl IAMSys {
    // IsAllowedServiceAccount - checks if the given service account is allowed to perform
    // actions. The permission of the parent user is checked first
    pub async fn is_allowed_service_account(&self, args: policy::Args, parent_user: &str) -> bool {
        if !parent_claim_matches(&args, parent_user) {
            return false;
        }

        let is_owner_derived = parent_user == self.auth.active_cred().read().access_key;
        let Some(combined_policy) = self.combined_service_account_policy(&args, parent_user, is_owner_derived).await else {
            return false;
        };

        let mut parent_args = args.clone();
        parent_args.account_name = parent_user.to_string();
        let parent_allows = is_owner_derived || combined_policy.is_allowed(&parent_args);

        // Sub policy if set, should be a string; reject malformed/malicious requests.
        let Some(sub_policy_type) = args.claims.get(&iam_policy_claim_name_sa()).and_then(|claim| claim.as_str()) else {
            return false;
        };

        if sub_policy_type == INHERITED_POLICY_TYPE {
            return parent_allows;
        }

        // 3. If an inline session-policy is present, evaluate it.
        let (has_session_policy, session_policy_allows) = is_allowed_by_session_policy_for_service_account(&args);
        // Sub policy not set: evaluate only the parent policies.
        (!has_session_policy || session_policy_allows) && parent_allows
    }

    // The policy a service account is evaluated with: the policies of its role ARN, else those of its parent user, else
    // those named by the policy claim. None when the request has to be rejected; empty (allow all) for the owner.
    pub(super) async fn combined_service_account_policy(&self, args: &policy::Args, parent_user: &str, is_owner_derived: bool) -> Option<policy::Policy> {
        if is_owner_derived {
            // All actions are allowed by default and no policy evaluation is
            // required.
            return Some(policy::Policy::default());
        }
        let role_arn = args.get_role_arn();
        let policies = if !role_arn.is_empty() {
            self.role_policies(&role_arn)?
        } else {
            // Check policy for parent user of service account.
            let mut parent_policies = match self.policy_db_get(parent_user, &args.groups).await {
                Ok(policies) => policies,
                Err(error) => {
                    iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                    return None;
                }
            };

            // Finally, if there is no parent policy, check if a policy claim is
            // present.
            if parent_policies.is_empty() {
                let (policy_set, _) = policy::get_policies_from_claims(&args.claims, &self.iam_policy_claim_name_open_id());
                parent_policies = policy_set.to_slice();
            }
            parent_policies
        };

        // Defensive code: Do not allow any operation if no policy is found.
        if policies.is_empty() {
            return None;
        }

        // Policies were found, evaluate all of them.
        let (available_policies, combined_policy) = self.merge_policies_or_log(&policies).await?;
        if available_policies.is_empty() {
            return None;
        }
        Some(combined_policy)
    }

    // The policies a role ARN maps to; None (logged) when the ARN does not parse.
    pub(super) fn role_policies(&self, role_arn: &str) -> Option<Vec<String>> {
        match arn::parse_text(role_arn) {
            Ok(parsed) => Some(new_mapped_policy(self.roles_map.read().get(&parsed).map_or("", std::string::String::as_str)).to_slice()),
            Err(error) => {
                iam_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("error parsing role ARN {role_arn}: {error}")), &[]);
                None
            }
        }
    }

    // The names of the policies that exist and their combination; None (logged) on failure.
    pub(super) async fn merge_policies_or_log(&self, policies: &[String]) -> Option<(String, policy::Policy)> {
        match self.store().merge_all_policies(&policies.join(",")).await {
            Ok(merged) => Some(merged),
            Err(error) => {
                iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                None
            }
        }
    }

    // IsAllowedSTS is meant for STS based temporary credentials,
    // which implements claims validation and verification other than
    // applying policies.
    pub async fn is_allowed_sts(&self, args: policy::Args, parent_user: &str) -> bool {
        // 1. Determine mapped policies and 2. combine them into a single combined policy.
        let is_owner_derived = parent_user == self.auth.active_cred().read().access_key;
        let Some(combined_policy) = self.combined_sts_policy(&args, parent_user, is_owner_derived).await else {
            return false;
        };

        // 3. If an inline session-policy is present, evaluate it.

        // Now check if we have a sessionPolicy.
        let (has_session_policy, session_policy_allows) = is_allowed_by_session_policy(&args);
        // Sub policy not set, this is most common since subPolicy
        // is optional, use the inherited policies.
        (!has_session_policy || session_policy_allows) && (is_owner_derived || combined_policy.is_allowed(&args))
    }

    // The policies the policy claim of the session token names; None when the claims have no policy claim (when claims
    // are set, they should have one).
    pub(super) fn policies_from_session_claim(&self, args: &policy::Args) -> Option<Vec<String>> {
        let (policy_set, found) = args.get_policies(&self.iam_policy_claim_name_open_id());
        found.then(|| policy_set.to_slice())
    }

    // The policy an STS credential is evaluated with: the policies of its role ARN, else those of its parent user,
    // else those named by the policy claim of the session token. None when the request has to be rejected; empty
    // (allow all) for the owner.
    pub(super) async fn combined_sts_policy(&self, args: &policy::Args, parent_user: &str, is_owner_derived: bool) -> Option<policy::Policy> {
        if is_owner_derived {
            // All actions are allowed by default and no policy evaluation is
            // required.
            return Some(policy::Policy::default());
        }
        let role_arn = args.get_role_arn();
        let policies = if !role_arn.is_empty() {
            // If a roleARN is present, the role policy is applied.
            self.role_policies(&role_arn)?
        } else {
            // Otherwise, inherit parent user's policy
            let mut parent_policies = match self.policy_db_get(parent_user, &args.groups).await {
                Ok(policies) => policies,
                Err(error) => {
                    iam_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("error fetching policies on {parent_user}: {error}")), &[]);
                    return None;
                }
            };

            // Finally, if there is no parent policy, check if a policy claim is
            // present in the session token.
            if parent_policies.is_empty() {
                // If there is no parent policy mapping, we fall back to
                // using policy claim from JWT.
                parent_policies = self.policies_from_session_claim(args)?;
            }
            parent_policies
        };

        // Defensive code: Do not allow any operation if no policy is found in the session token
        if policies.is_empty() {
            return None;
        }

        // Policies were found, evaluate all of them.
        let (available_policies, combined_policy) = self.merge_policies_or_log(&policies).await?;
        if available_policies.is_empty() {
            // all policies presented in the claim should exist
            iam_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("expected policy ({:?}) missing from the JWT claim {}, rejecting the request", policies, self.iam_policy_claim_name_open_id())), &[]);
            return None;
        }
        Some(combined_policy)
    }
}

#[cfg(test)]
mod combined_policy_tests;
