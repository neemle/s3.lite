use crate::s3_client::pkg::set;

// ParentUserInfo contains extra info about a the parent user.
#[derive(Default, Clone)]
pub struct ParentUserInfo {
    pub sub_claim_value: String,
    pub role_arns: set::StringSet,
}
