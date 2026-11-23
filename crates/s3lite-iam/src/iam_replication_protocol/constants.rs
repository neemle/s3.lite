use crate::*;
use std::sync::LazyLock;

pub static IAM_REVISION_INSTANCE: LazyLock<String> = LazyLock::new(must_get_uuid);
