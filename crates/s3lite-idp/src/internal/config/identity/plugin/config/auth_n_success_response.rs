use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// AuthNSuccessResponse - represents the response from the authentication plugin
// service.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct AuthNSuccessResponse {
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "maxValiditySeconds")]
    pub max_validity_seconds: i64,
    #[serde(rename = "claims")]
    pub claims: HashMap<String, serde_json::Value>,
}
