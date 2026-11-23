use crate::prelude::*;
use crate::admin_types;
use crate::cmd::admin_handlers::ServicePeerResult;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "serviceResult")]
pub(crate) struct ServiceResult {
    #[serde(rename = "action")]
    pub action: admin_types::ServiceAction,
    #[serde(rename = "dryRun")]
    pub dry_run: bool,
    #[serde(rename = "results", default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<ServicePeerResult>,
}
