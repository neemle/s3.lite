use serde::{Deserialize, Serialize};
use crate::users::GroupPolicyEntities;

/// UserPolicyEntities - policy entities for a user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPolicyEntities {
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "policies")]
    pub policies: Option<Vec<String>>,
    #[serde(rename = "memberOfMappings", skip_serializing_if = "Option::is_none")]
    pub member_of_mappings: Option<Vec<GroupPolicyEntities>>,
}
