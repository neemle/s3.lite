use serde::{Deserialize, Serialize};

/// GroupPolicyEntities - policy entities for a group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupPolicyEntities {
    #[serde(rename = "group")]
    pub group: String,
    #[serde(rename = "policies")]
    pub policies: Vec<String>,
}
