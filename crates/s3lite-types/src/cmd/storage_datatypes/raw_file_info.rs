use serde::{Deserialize, Serialize};

// RawFileInfo - represents raw file stat information as byte array.
// The above means that any added/deleted fields are incompatible.
// Make sure to bump the internode version at storage-rest-common.go
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct RawFileInfo {
    // Content of entire xl.meta (may contain data depending on what was requested by the caller.
    #[serde(rename = "b")]
    pub buf: Option<Vec<u8>>, // allownil
}
