use serde::{Deserialize, Serialize};

// anonymous struct in Go: SASL struct {...} `json:"sasl"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct KafkaArgsSASL {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "username")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "mechanism")]
    pub mechanism: String,
}
