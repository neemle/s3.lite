use serde::{Deserialize, Serialize};

// anonymous struct `SASL` of Config
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ConfigSASL {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "username")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "mechanism")]
    pub mechanism: String,
}
