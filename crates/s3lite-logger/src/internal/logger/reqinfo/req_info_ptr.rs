use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use crate::internal::logger::reqinfo::key_val::KeyVal;
use crate::internal::logger::reqinfo::req_info_2::ReqInfo;

/// Go `logger.GetReqInfo(ctx).SetTags(...)` -- GetReqInfo returns `Option<Arc<ReqInfo>>` here; these are the
/// nil-tolerant method forwards on that pointer.
pub trait ReqInfoPtr {
    fn set_tags(&self, key: &str, value: &str);
    fn append_tags(&self, key: &str, value: &str);
    fn get_tags(&self) -> Vec<KeyVal>;
    fn get_tags_map(&self) -> HashMap<String, String>;
}

impl ReqInfoPtr for Option<Arc<ReqInfo>> {
    fn set_tags(&self, key: &str, value: &str) {
        if let Some(info) = self {
            info.set_tags(key, value);
        }
    }
    fn append_tags(&self, key: &str, value: &str) {
        if let Some(info) = self {
            info.append_tags(key, value);
        }
    }
    fn get_tags(&self) -> Vec<KeyVal> {
        match self {
            Some(info) => info.get_tags(),
            None => Vec::new(),
        }
    }
    fn get_tags_map(&self) -> HashMap<String, String> {
        match self {
            Some(info) => info.get_tags_map(),
            None => HashMap::new(),
        }
    }
}
