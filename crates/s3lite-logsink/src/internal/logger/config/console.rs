use serde::{Deserialize, Serialize};

// Console logger target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Console {
    #[serde(rename = "enabled")]
    pub enabled: bool,
}
