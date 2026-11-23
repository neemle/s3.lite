use s3lite_types::cmd::FileInfo;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::cmd::object_api_interface::WalkVersionsSortOrder;

// WalkOptions provides filtering, marker and other Walk() specific options.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WalkOptions {
    #[serde(skip)]
    pub filter: Option<Arc<dyn Fn(FileInfo) -> bool + Send + Sync>>, // return WalkFilter returns 'true/false'
    #[serde(rename = "Marker")]
    pub marker: String,                                              // set to skip until this object
    #[serde(rename = "LatestOnly")]
    pub latest_only: bool,                                            // returns only latest versions for all matching objects
    #[serde(rename = "AskDisks")]
    pub ask_disks: String,                                            // dictates how many disks are being listed
    #[serde(rename = "VersionsSort")]
    pub versions_sort: WalkVersionsSortOrder,                         // sort order for versions of the same object; default: Ascending order in ModTime
    #[serde(rename = "Limit")]
    pub limit: i32,                                                  // maximum number of items, 0 means no limit
}
