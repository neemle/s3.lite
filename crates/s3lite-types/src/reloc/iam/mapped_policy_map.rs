use crate::reloc::iam::MappedPolicy;

// The concurrent map of the policy names mapped to users, STS accounts or groups.
pub type MappedPolicyMap = dashmap::DashMap<String, MappedPolicy>;
