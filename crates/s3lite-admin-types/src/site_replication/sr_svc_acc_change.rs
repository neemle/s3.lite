use serde::{Deserialize, Serialize};
use crate::site_replication::SRSvcAccCreate;
use crate::site_replication::SRSvcAccUpdate;
use crate::site_replication::SRSvcAccDelete;

/// SRSvcAccChange - sum-type to represent an svc account change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRSvcAccChange {
    #[serde(rename = "crSvcAccCreate")]
    pub create: Option<SRSvcAccCreate>,
    #[serde(rename = "crSvcAccUpdate")]
    pub update: Option<SRSvcAccUpdate>,
    #[serde(rename = "crSvcAccDelete")]
    pub delete: Option<SRSvcAccDelete>,
}
