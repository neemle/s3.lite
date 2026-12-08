use serde::{Deserialize, Serialize};

/// SRRemoveReq - arg body for SRRemoveReq
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRRemoveReq {
    #[serde(rename = "requestingDepID")]
    pub requesting_dep_id: String,
    // Go: a nil []string, which is what a remove-all request sends, encodes as `null`.
    #[serde(rename = "sites", deserialize_with = "crate::nullable_map::vec_null_ok")]
    pub site_names: Vec<String>,
    #[serde(rename = "all")]
    pub remove_all: bool, // true if all sites are to be removed.
}
