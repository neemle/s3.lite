use crate::domain::policy::policy::Policy;

/// DefaultPolicy - canned default policy.
#[derive(Clone, Debug)]
pub struct DefaultPolicy {
    pub name: String,
    pub definition: Policy,
}
