use serde::{Deserialize, Serialize};

// anonymous Erasure struct of formatErasureV2 / formatErasureV3
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatErasureV2_Erasure")]
pub struct FormatErasureV2Erasure {
    #[serde(rename = "version", default)]
    pub version: String, // Version of 'xl' format.
    #[serde(rename = "this", default)]
    pub this: String, // This field carries assigned disk uuid.
    // Sets field carries the input disk order generated the first
    // time when fresh disks were supplied, it is a two dimensional
    // array second dimension represents list of disks used per set.
    #[serde(rename = "sets", default)]
    pub sets: Vec<Vec<String>>,
    // Distribution algorithm represents the hashing algorithm
    // to pick the right set index for an object.
    #[serde(rename = "distributionAlgo", default)]
    pub distribution_algo: String,
}
