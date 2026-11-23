use crate::*;
use std::sync::LazyLock;
use regex::Regex;

pub const REPLICATION_DIR: &str = ".replication";

pub const RESYNC_FILE_NAME: &str = "resync.bin";

pub const RESYNC_META_FORMAT: i32 = 1;

pub const RESYNC_META_VERSION_V1: i32 = 1;

pub const RESYNC_META_VERSION: i32 = RESYNC_META_VERSION_V1;

pub static CONTENT_RANGE_REGEXP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"bytes ([0-9]+)-([0-9]+)/([0-9]+|\*)").unwrap());

pub static REPLICATION_MRF_DIR: LazyLock<String> = LazyLock::new(|| format!("{}{}{}{}{}", BUCKET_META_PREFIX, SLASH_SEPARATOR, REPLICATION_DIR, SLASH_SEPARATOR, "mrf"));

pub const MRF_META_FORMAT: i32 = 1;

pub const MRF_META_VERSION_V1: i32 = 1;

pub const MRF_META_VERSION: i32 = MRF_META_VERSION_V1;
