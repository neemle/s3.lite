use serde::{Deserialize, Serialize};

/// SRSTSCredential - represents an STS credential to be replicated.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRSTSCredential {
    #[serde(rename = "accessKey")]
    pub access_key: String,
    #[serde(rename = "secretKey")]
    pub secret_key: String,
    #[serde(rename = "sessionToken")]
    pub session_token: String,
    #[serde(rename = "parentUser")]
    pub parent_user: String,
    #[serde(rename = "parentPolicyMapping")]
    pub parent_policy_mapping: String,
}
