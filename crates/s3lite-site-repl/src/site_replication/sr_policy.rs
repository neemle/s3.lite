use crate::admin_types;

#[derive(Clone, Debug, Default)]
pub struct SrPolicy {
    pub sriam_policy: admin_types::SRIAMPolicy,
    pub deployment_id: String,
}

impl std::ops::Deref for SrPolicy {
    type Target = admin_types::SRIAMPolicy;
    fn deref(&self) -> &Self::Target {
        &self.sriam_policy
    }
}
