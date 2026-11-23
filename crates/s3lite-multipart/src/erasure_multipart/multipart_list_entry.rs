use crate::*;

pub struct MultipartListEntry {
    pub upload: Option<MultipartInfo>,
    pub common_prefix: String,
}
