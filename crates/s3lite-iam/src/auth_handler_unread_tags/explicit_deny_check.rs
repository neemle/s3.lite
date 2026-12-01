use crate::*;
use std::collections::HashMap;
use crate::internal::auth;
use crate::pkg::policy;

// What is needed to decide whether the request's action is explicitly denied to the caller.
pub(super) struct ExplicitDenyCheck<'a, 'auth> {
    pub(super) auth: &'a AuthCtx<'auth>,
    pub(super) request_head: &'a ReqHead,
    pub(super) action: policy::Action,
    pub(super) tags: TagCtx<'a>,
    pub(super) bucket: String,
    pub(super) object: String,
    pub(super) version_id: String,
    pub(super) region: String,
}

impl ExplicitDenyCheck<'_, '_> {
    pub(super) fn condition_values(&self, location: &str, cred: &auth::Credentials) -> HashMap<String, Vec<String>> {
        let mut values = get_condition_values_with_tags(self.auth.iam, self.request_head, location, cred, self.tags);
        if action_uses_object_version(self.action) {
            if self.version_id.is_empty() {
                values.remove("versionid");
            } else {
                values.insert("versionid".to_string(), vec![self.version_id.clone()]);
            }
        }
        values
    }

    // Does a Deny statement of the bucket policy match the anonymous request?
    pub(super) async fn denied_for_anonymous(&self) -> bool {
        let Ok(bucket_policy) = self.auth.policy_sys().get_value(&self.bucket).await else {
            return false;
        };
        let args = policy::BucketPolicyArgs {
            action: self.action,
            bucket_name: self.bucket.clone(),
            object_name: self.object.clone(),
            condition_values: self.condition_values(&self.region, &auth::anonymous_credentials()),
            is_owner: false,
            ..Default::default()
        };
        bucket_policy.statements.iter().filter(|statement| statement.effect == policy::DENY).any(|statement| {
            let mut probe = statement.clone();
            probe.effect = policy::ALLOW;
            probe.is_allowed(&args)
        })
    }

    // Does a policy of the credential deny the action?
    pub(super) async fn denied_for_credentials(&self, cred: &auth::Credentials) -> bool {
        let args = policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: self.action,
            bucket_name: self.bucket.clone(),
            object_name: self.object.clone(),
            condition_values: self.condition_values("", cred),
            is_owner: false,
            claims: cred.claims.clone(),
            deny_only: true,
            ..Default::default()
        };
        let iam_sys = &self.auth.iam_sys();
        if self.auth.authz_plugin().is_some() {
            return !iam_sys.is_allowed(args).await;
        }
        if !iam_sys.initialized() {
            return false;
        }
        for policies in iam_sys.policy_sets_for_explicit_deny(cred).await {
            if !policies.is_empty() && !policy::merge_all_policies(&policies).is_allowed(&args) {
                return true;
            }
        }
        false
    }
}
