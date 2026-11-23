use serde::{Deserialize, Serialize};
use std::borrow::Cow;

// ---------------------------------------------------------------------------------------------
// Replication status / retention / legal hold

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ReplicationStatus(pub Cow<'static, str>);

impl Default for ReplicationStatus {
    fn default() -> Self {
        ReplicationStatus(Cow::Borrowed(""))
    }
}
