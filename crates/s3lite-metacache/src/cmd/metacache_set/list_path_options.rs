use s3lite_time::Timestamp;
use crate::cmd::metacache::{Metacache, SCAN_STATE_STARTED};
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use crate::cmd::metacache_stream::{
    METACACHE_STREAM_VERSION, MetacacheBlock, MetacacheReader, ReadFilter, new_metacache_reader,
};
use crate::host::{DefaultMetacacheHost, MetacacheHost};
use crate::peer::MetacachePeerRef;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::internal::bucket::{lifecycle, versioning};
use crate::internal::bucket::object::lock;
use crate::pkg::console;
use futures::future::BoxFuture;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc::Receiver;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::erasure::WalkDirOptions;
use anyhow::anyhow;

//go:generate msgp -file $GOFILE -unexported

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "listPathOptions")]
pub struct ListPathOptions {
    // ID of the listing.
    // This will be used to persist the list.
    #[serde(rename = "ID")]
    pub id: String,

    // Bucket of the listing.
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Directory inside the bucket.
    // When unset listPath will set this based on Prefix
    #[serde(rename = "BaseDir")]
    pub base_dir: String,

    // Scan/return only content with prefix.
    #[serde(rename = "Prefix")]
    pub prefix: String,

    // FilterPrefix will return only results with this prefix when scanning.
    // Should never contain a slash.
    // Prefix should still be set.
    #[serde(rename = "FilterPrefix")]
    pub filter_prefix: String,

    // Marker to resume listing.
    // The response will be the first entry >= this object name.
    #[serde(rename = "Marker")]
    pub marker: String,

    // Limit the number of results.
    #[serde(rename = "Limit")]
    pub limit: i32,

    // The number of disks to ask.
    #[serde(rename = "AskDisks")]
    pub ask_disks: String,

    // InclDeleted will keep all entries where latest version is a delete marker.
    #[serde(rename = "InclDeleted")]
    pub incl_deleted: bool,

    // Scan recursively.
    // If false only main directory will be scanned.
    // Should always be true if Separator is n SlashSeparator.
    #[serde(rename = "Recursive")]
    pub recursive: bool,

    // Separator to use.
    #[serde(rename = "Separator")]
    pub separator: String,

    // Create indicates that the lister should not attempt to load an existing cache.
    #[serde(rename = "Create")]
    pub create: bool,

    // Include pure directories.
    #[serde(rename = "IncludeDirectories")]
    pub include_directories: bool,

    // Transient is set if the cache is transient due to an error or being a reserved bucket.
    // This means the cache metadata will not be persisted on disk.
    // A transient result will never be returned from the cache so knowing the list id is required.
    #[serde(rename = "Transient")]
    pub transient: bool,

    // Versioned is this a ListObjectVersions call.
    #[serde(rename = "Versioned")]
    pub versioned: bool,
    // V1 listing type
    #[serde(rename = "V1")]
    pub v1: bool,

    // Versioning config is used for if the path
    // has versioning enabled.
    #[serde(skip)]
    pub versioning: Option<versioning::Versioning>,

    // Lifecycle performs filtering based on lifecycle.
    // This will filter out objects if the most recent version should be deleted by lifecycle.
    // Is not transferred across request calls.
    #[serde(skip)]
    pub lifecycle: Option<Arc<lifecycle::Lifecycle>>,

    // Retention configuration, needed to be passed along with lifecycle if set.
    #[serde(skip)]
    pub retention: lock::Retention,

    // Replication configuration
    #[serde(skip)]
    pub replication: ReplicationConfig,

    // StopDiskAtLimit will stop listing on each disk when limit number off objects has been returned.
    #[serde(rename = "StopDiskAtLimit")]
    pub stop_disk_at_limit: bool,

    // pool and set of where the cache is located.
    pub pool: i32,
    pub set: i32,

    // What the listing reads from the server (debug switch, bucket configuration, lifecycle/replication trigger).
    // Local to the node that lists: never sent, and absent on options decoded from a peer (see `host()`).
    #[serde(skip)]
    pub host: Option<Arc<dyn MetacacheHost>>,
}

impl std::fmt::Display for ListPathOptions {
    // stand-in for Go's %#v
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "cmd.listPathOptions{{ID:{:?}, Bucket:{:?}, BaseDir:{:?}, Prefix:{:?}, FilterPrefix:{:?}, Marker:{:?}, Limit:{}, AskDisks:{:?}, InclDeleted:{}, Recursive:{}, Separator:{:?}, Create:{}, IncludeDirectories:{}, Transient:{}, Versioned:{}, V1:{}, StopDiskAtLimit:{}, pool:{}, set:{}}}",
            self.id, self.bucket, self.base_dir, self.prefix, self.filter_prefix, self.marker, self.limit, self.ask_disks,
            self.incl_deleted, self.recursive, self.separator, self.create, self.include_directories, self.transient,
            self.versioned, self.v1, self.stop_disk_at_limit, self.pool, self.set
        )
    }
}
