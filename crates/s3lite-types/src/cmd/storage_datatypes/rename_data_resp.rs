use serde::{Deserialize, Serialize};

// RenameDataResp - RenameData()'s response.
// Provides information about the final state of Rename()
//   - on xl.meta (array of versions) on disk to check for version disparity
//   - on rewrite dataDir on disk that must be additionally purged
//     only after as a 2-phase call, allowing the older dataDir to
//     hang-around in-case we need some form of recovery.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct RenameDataResp {
    #[serde(rename = "s")]
    pub sign: Vec<u8>,
    #[serde(rename = "od")]
    pub old_data_dir: String, // contains '<uuid>', it is designed to be passed as value to Delete(bucket, pathJoin(object, dataDir))
}
