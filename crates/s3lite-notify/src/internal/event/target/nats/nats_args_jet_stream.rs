use serde::{Deserialize, Serialize};

// anonymous struct in the reference: JetStream struct {...} `json:"jetStream"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NATSArgsJetStream {
    #[serde(rename = "enable")]
    pub enable: bool,
}
