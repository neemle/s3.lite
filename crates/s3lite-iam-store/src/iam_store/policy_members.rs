use crate::prelude::*;
use s3lite_types::reloc::iam::MappedPolicy;
use crate::s3_client::pkg::set;
use crate::iam_store::iam_format_policy_cache::decoded_name;
use crate::iam_store::name_decoder::NameDecoder;

/// Collects, per policy, the decoded names of the users or groups mapped to it, restricted to the queried policies
/// (all policies when none were queried).
pub(super) struct PolicyMembers<'a> {
    pub(super) queried_policies: &'a set::StringSet,
    pub(super) decode_func: NameDecoder<'a>,
    pub(super) members_by_policy: HashMap<String, set::StringSet>,
}

impl<'a> PolicyMembers<'a> {
    pub(super) fn new(queried_policies: &'a set::StringSet, decode_func: NameDecoder<'a>) -> Self {
        Self { queried_policies, decode_func, members_by_policy: HashMap::new() }
    }

    pub(super) fn add(&mut self, name: &str, mapped_policy: &MappedPolicy) {
        let decoded = decoded_name(self.decode_func, name);

        let mut common_policy_set = mapped_policy.policy_set();
        if !self.queried_policies.is_blank() {
            common_policy_set = common_policy_set.intersection(self.queried_policies.clone());
        }
        for policy in common_policy_set.to_slice() {
            match self.members_by_policy.get_mut(&policy) {
                None => {
                    self.members_by_policy.insert(policy, set::create_string_set(vec![decoded.clone()]));
                }
                Some(members) => {
                    members.add_entry(&decoded);
                }
            }
        }
    }
}
