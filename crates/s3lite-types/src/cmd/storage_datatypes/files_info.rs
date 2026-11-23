use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::FileInfo;

// FilesInfo represent a list of files, additionally
// indicates if the list is last.
//
//msgp:tuple FileInfo
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct FilesInfo {
    #[serde(rename = "Files")]
    pub files: Vec<FileInfo>,
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,
}
