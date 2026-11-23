"""Names of the service-core prelude and their real paths (used by fixmissing.py and for repairing `use crate::Name;` lines)."""
PRELUDE = {
    "HashMap": "std::collections::HashMap", "HashSet": "std::collections::HashSet", "BTreeMap": "std::collections::BTreeMap",
    "VecDeque": "std::collections::VecDeque", "Arc": "std::sync::Arc", "Mutex": "std::sync::Mutex", "RwLock": "std::sync::RwLock",
    "Duration": "std::time::Duration", "SystemTime": "std::time::SystemTime", "Bytes": "bytes::Bytes",
    "Serialize": "serde::Serialize", "Deserialize": "serde::Deserialize", "anyhow": "anyhow::anyhow", "bail": "anyhow::bail",
    "Error": "crate::prelude::Error", "Result": "crate::prelude::Result", "default_vec": "crate::prelude::default_vec",
    "SysDirs": "s3lite_kernel::domain::kernel::sysdirs::SysDirs", "MetaPrefix": "s3lite_kernel::domain::kernel::metaprefix::MetaPrefix",
}
