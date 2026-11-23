use serde::{Deserialize, Serialize};

// BatchKeyRotateNotification success or failure notification endpoint for each job attempts
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchKeyRotateNotification {
    #[serde(rename = "endpoint", default)]
    pub endpoint: String,
    #[serde(rename = "token", default)]
    pub token: String,
}
