use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// VolInfo - represents volume stat information.
// The above means that any added/deleted fields are incompatible.
//
//msgp:tuple VolInfo
// TODO(port): msgp tuple encoding
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct VolInfo {
    // Name of the volume.
    #[serde(rename = "Name")]
    pub name: String,

    // Date and time when the volume was created.
    #[serde(rename = "Created")]
    pub created: Timestamp,

    // total VolInfo counts
    #[serde(skip)]
    pub count: isize,

    // Date and time when the volume was deleted, if Deleted
    #[serde(rename = "Deleted")]
    pub deleted: Timestamp,
}
