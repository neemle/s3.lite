use serde::{Deserialize, Serialize};

/// PolicyEntitiesQuery - contains the filtering parameters for fetching policy entities.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyEntitiesQuery {
    #[serde(rename = "Users")]
    pub users: Vec<String>,
    #[serde(rename = "Groups")]
    pub groups: Vec<String>,
    #[serde(rename = "Policy")]
    pub policy: Vec<String>,
}
