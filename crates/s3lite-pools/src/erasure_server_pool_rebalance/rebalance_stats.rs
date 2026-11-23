use crate::prelude::*;
use crate::*;
use crate::erasure_server_pool_rebalance::rebalance_info::RebalanceInfo;

// go:generate msgp -file $GOFILE -unexported
// (msgp codegen skipped: serde + rmp-serde on the types below)

// rebalanceStats contains per-pool rebalance statistics like number of objects,
// versions and bytes rebalanced out of a pool
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "rebalanceStats")]
pub struct RebalanceStats {
    #[serde(rename = "ifs")]
    pub init_free_space: u64, // Pool free space at the start of rebalance
    #[serde(rename = "ic")]
    pub init_capacity: u64, // Pool capacity at the start of rebalance

    #[serde(rename = "bus")]
    pub buckets: Vec<String>, // buckets being rebalanced or to be rebalanced
    #[serde(rename = "rbs")]
    pub rebalanced_buckets: Vec<String>, // buckets rebalanced
    #[serde(rename = "bu")]
    pub bucket: String, // Last rebalanced bucket
    #[serde(rename = "ob")]
    pub object: String, // Last rebalanced object
    #[serde(rename = "no")]
    pub num_objects: u64, // Number of objects rebalanced
    #[serde(rename = "nv")]
    pub num_versions: u64, // Number of versions rebalanced
    #[serde(rename = "bs")]
    pub bytes: u64, // Number of bytes rebalanced
    #[serde(rename = "par")]
    pub participating: bool,
    #[serde(rename = "inf")]
    pub info: RebalanceInfo,
}

impl RebalanceStats {
pub fn update(&mut self, bucket: &str, file_info: &FileInfo) {
        let rs = self;
        if file_info.is_latest {
            rs.num_objects += 1;
        }

        rs.num_versions += 1;
        let mut on_disk_sz = 0i64;
        // DataBlocks comes from xl.meta and only fi.Deleted is checked above, so a
        // zero here is an integer divide-by-zero rather than a bad statistic. This
        // path does not build an Erasure, so NewErasure's validation does not cover
        // it; leave the size at zero for metadata that cannot describe a layout.
        if !file_info.deleted && file_info.erasure.data_blocks > 0 {
            on_disk_sz = file_info.size * (file_info.erasure.data_blocks + file_info.erasure.parity_blocks) as i64 / file_info.erasure.data_blocks as i64;
        }
        rs.bytes += on_disk_sz as u64;
        rs.bucket = bucket.to_string();
        rs.object = file_info.name.clone();
    }
}
