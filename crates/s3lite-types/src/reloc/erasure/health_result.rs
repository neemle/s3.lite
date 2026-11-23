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
use crate::reloc::erasure::health_result_es_health::HealthResultESHealth;

// HealthResult returns the current state of the system, also
// additionally with any specific heuristic information which
// was queried
#[derive(Clone, Debug, Default)]
pub struct HealthResult {
    pub healthy: bool,
    pub healthy_read: bool,
    pub healing_drives: i32,
    pub es_health: Vec<HealthResultESHealth>,
    pub write_quorum: i32,
    pub read_quorum: i32,
    pub using_defaults: bool,
}

impl HealthResult {
pub fn string(&self) -> String {
        let mut str = String::new();
        for (i, es) in self.es_health.iter().enumerate() {
            str.push_str("(Pool: ");
            str.push_str(&es.pool_id.to_string());
            str.push_str(" Set: ");
            str.push_str(&es.set_id.to_string());
            str.push_str(" Healthy: ");
            str.push_str(&es.healthy.to_string());
            if i == 0 {
                str.push_str(")");
            } else {
                str.push_str(") | ");
            }
        }
        str
    }
}
