use base64::Engine as _;
use s3lite_kernel::internal::ioutil as xioutil;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;
use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use digest::DynDigest;
use tokio::io::{AsyncRead, AsyncReadExt};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_logger::internal::logger;
use crate::reloc::replication::{
    REPLICATION_RESET, REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS,
    REPLICA_TIMESTAMP, ReplicationState, equals, replication_statuses_map,
    version_purge_statuses_map,
};
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use crate::cmd::storage_datatypes::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use crate::cmd::storage_errors::StorageError;
use s3lite_kernel::domain::kernel::miscutil::{ceil_frac, unwrap_all};
use const_format::concatcp;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_kernel::domain::kernel::amztime;
use chrono::{TimeZone, Utc};
use std::sync::{Arc, LazyLock};
use crate::reloc::msgp_read::{read_field, read_map_fields};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::reloc::erasure::bitrot_algorithm::BitrotAlgorithm;

// BitrotStreamSpec describes the stream `bitrotVerify` checks: the expected file size, the part and shard sizes it
// was written with and the algorithm.
pub struct BitrotStreamSpec {
    pub want_size: i64,
    pub part_size: i64,
    pub shard_size: i64,
    pub algo: BitrotAlgorithm,
}
