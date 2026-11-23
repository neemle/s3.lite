use crate::GroupStatus;
use serde::{Deserialize, Serialize};

/// GroupAddRemove is type for adding/removing members to/from a group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupAddRemove {
    #[serde(rename = "group")]
    pub group: String,
    #[serde(rename = "members")]
    pub members: Vec<String>,
    #[serde(rename = "groupStatus")]
    pub status: GroupStatus,
    #[serde(rename = "isRemove")]
    pub is_remove: bool,
}
