use serde::{Deserialize, Serialize};
use crate::users::GroupAddRemove;

/// SRGroupInfo - represents a regular (IAM) user to be replicated.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRGroupInfo {
    #[serde(rename = "updateReq")]
    pub update_req: GroupAddRemove,
}
