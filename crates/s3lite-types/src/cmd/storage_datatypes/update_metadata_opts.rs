use serde::{Deserialize, Serialize};

// UpdateMetadataOpts provides an optional input to indicate if xl.meta updates need to be fully synced to disk.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct UpdateMetadataOpts {
    #[serde(rename = "np")]
    pub no_persistence: bool,
}
