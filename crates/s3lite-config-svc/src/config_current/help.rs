use crate::internal::config;
use serde::{Deserialize, Serialize};

/// Help - return sub-system level help
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Help {
    #[serde(rename = "subSys")]
    pub sub_sys: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "multipleTargets")]
    pub multiple_targets: bool,
    #[serde(rename = "keysHelp")]
    pub keys_help: config::HelpKVS,
}
