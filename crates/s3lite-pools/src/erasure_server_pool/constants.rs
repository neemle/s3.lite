use crate::prelude::*;
use crate::*;
use crate::internal::cachevalue;
use std::sync::LazyLock;

pub static LIST_BUCKETS_CACHE: LazyLock<Arc<cachevalue::Cache<Vec<BucketInfo>>>> = LazyLock::new(cachevalue::new);

pub const VMWARE: &str = "VMWare";
