use serde::{Deserialize, Serialize};

// AuthNErrorResponse - represents an error response from the authN plugin.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct AuthNErrorResponse {
    #[serde(rename = "reason")]
    pub reason: String,
}
