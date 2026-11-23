use crate::de_vec_nil;
use crate::ser_vec_nil;
use serde::{Deserialize, Serialize};

/// PolicyEntities - policy entities (users and groups) for a policy.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyEntities {
    #[serde(rename = "policy")]
    pub policy: String,
    #[serde(rename = "users", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub users: Vec<String>,
    #[serde(rename = "groups", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub groups: Vec<String>,
}
