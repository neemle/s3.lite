use std::collections::HashMap;
use crate::pkg::policy;
use crate::pkg::policy::condition;
use crate::auth_handler_unread_tags::object_tags::{combine_existing_object_tags, existing_object_tags_candidates_for};

// The tag sets that the statements of the policies ask for, collected while the policies are walked.
#[derive(Default)]
pub(super) struct TagDemands {
    pub(super) allows: Vec<Vec<HashMap<String, String>>>, // per policy set, the tags its Allow statements ask for
    pub(super) denies: Vec<Vec<HashMap<String, String>>>, // per Deny statement, alternative tags that keep it from matching
}

impl TagDemands {
    // Collects the tags of a statement that applies to action on the object, whatever its conditions.
    pub(super) fn collect(&mut self, from_set: &mut Vec<HashMap<String, String>>, effect: policy::Effect, conditions: &condition::Functions, values: &HashMap<String, Vec<String>>) {
        let candidates = existing_object_tags_candidates_for(effect, conditions, values);
        if effect == policy::ALLOW {
            from_set.extend(candidates);
        } else if !candidates.is_empty() {
            self.denies.push(candidates);
        }
    }

    // The statements of the bucket policy that apply to the request become one policy set.
    pub(super) fn collect_bucket_policy(&mut self, bucket_policy: &policy::BucketPolicy, args: &policy::BucketPolicyArgs, values: &HashMap<String, Vec<String>>) {
        let mut from_set: Vec<HashMap<String, String>> = Vec::new();
        for statement in bucket_policy.statements.iter() {
            let mut probe = statement.clone();
            probe.effect = policy::ALLOW;
            probe.conditions = Default::default();
            if probe.is_allowed(args) {
                self.collect(&mut from_set, statement.effect, &statement.conditions, values);
            }
        }
        self.allows.push(from_set);
    }

    // The statements of the policies that apply to the request become one policy set.
    pub(super) fn collect_policy_set(&mut self, policies: &[policy::Policy], args: &policy::Args, values: &HashMap<String, Vec<String>>) {
        let mut from_set: Vec<HashMap<String, String>> = Vec::new();
        for statement in policies.iter().flat_map(|policy| policy.statements.iter()) {
            let mut probe = statement.clone();
            probe.effect = policy::ALLOW;
            probe.conditions = Default::default();
            if probe.is_allowed(args) {
                self.collect(&mut from_set, statement.effect, &statement.conditions, values);
            }
        }
        self.allows.push(from_set);
    }

    pub(super) fn combined(mut self) -> Vec<String> {
        self.allows.extend(self.denies);
        combine_existing_object_tags(self.allows)
    }
}
