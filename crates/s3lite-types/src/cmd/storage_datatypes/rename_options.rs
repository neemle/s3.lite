use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::BaseOptions;

// RenameOptions represents rename API options, currently its same as BaseOptions
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct RenameOptions {
    #[serde(flatten)]
    pub base_options: BaseOptions,
}
