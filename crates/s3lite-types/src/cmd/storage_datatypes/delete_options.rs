use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::BaseOptions;

//msgp:clearomitted

//go:generate msgp -file=$GOFILE

// DeleteOptions represents the disk level delete options available for the APIs
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DeleteOptions {
    #[serde(flatten)]
    pub base_options: BaseOptions,
    #[serde(rename = "r")]
    pub recursive: bool,
    #[serde(rename = "i")]
    pub immediate: bool,
    #[serde(rename = "u")]
    pub undo_write: bool,
    // OldDataDir of the previous object
    #[serde(rename = "o", default, skip_serializing_if = "String::is_empty")]
    pub old_data_dir: String, // old data dir used only when to revert a rename()
}
