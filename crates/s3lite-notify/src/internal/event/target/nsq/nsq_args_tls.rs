use serde::{Deserialize, Serialize};

// anonymous struct in Go: TLS struct {...} `json:"tls"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NSQArgsTLS {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "skipVerify")]
    pub skip_verify: bool,
}
