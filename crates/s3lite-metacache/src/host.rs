//! What the listing cache reads from the server that owns it (hook seam, W4).
//!
//! The cache stems used to read a handful of statics and services of the root crate: the debug switch
//! (`serverDebugLog`), the object layer (`newObjectLayerFn`, used to wait for readiness and to delete cache blocks
//! through the erasure pools), the bucket configuration systems (`globalLifecycleSys`, `globalBucketVersioningSys`,
//! `globalBucketObjectLockSys`, `globalBucketMetadataSys`, `globalBucketTargetSys`) and the lifecycle / replication
//! trigger of the listing filter (`triggerExpiryAndRepl`). Statics do not move into this crate: the manager
//! ([`metacacheManager::new`](crate::cmd::metacacheManager::new)) and the listing options
//! ([`listPathOptions::host`](crate::cmd::listPathOptions)) carry an `Arc<dyn MetacacheHost>` handed in by whoever builds
//! them (services: `RootMetacacheHost`); nothing is installed process-wide.
//!
//! [`DefaultMetacacheHost`] (library use, unit tests of this crate) answers with what the static has before the server
//! starts: debug logging off, no object layer, no bucket configuration, no lifecycle or replication action.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::cmd::{listPathOptions, metaCacheEntry};
use crate::internal::bucket::{lifecycle, object::lock, versioning};
use s3lite_ctx::Ctx;
use s3lite_types::reloc::usage_cache::replicationConfig;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::Arc;

/// The bucket configuration a listing consults: what `listPathOptions::setBucketMeta` loads once per listing.
#[derive(Clone, Default)]
pub struct BucketListingMeta {
    /// Lifecycle rules (filters expired objects out of the listing).
    pub lifecycle: Option<Arc<lifecycle::Lifecycle>>,
    /// Versioning configuration (decides whether a path is versioned).
    pub versioning: Option<versioning::Versioning>,
    /// Object-lock retention (passed along with lifecycle).
    pub retention: lock::Retention,
    /// Replication configuration and its remote targets.
    pub replication: replicationConfig,
}

/// Whether the object layer can delete whole prefixes (Go: `objAPI.(deleteAllStorager)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteAllSupport {
    /// The object layer has not been installed yet.
    NoObjectLayer,
    /// The installed object layer cannot delete a whole prefix (Go: not a `deleteAllStorager`).
    Unsupported,
    /// The object layer implements [`MetacacheHost::delete_all`].
    Supported,
}

/// What the listing cache needs from the running server. Every method has the pre-start default documented in the module.
#[async_trait::async_trait]
pub trait MetacacheHost: Send + Sync + 'static {
    /// The system directory of this deployment (the volume the cache blocks live below); default: the standard name.
    fn sys_dirs(&self) -> SysDirs {
        SysDirs::standard()
    }
    /// `serverDebugLog`: print listing debug output to the console.
    fn debug_log(&self) -> bool {
        false
    }
    /// `newObjectLayerFn() != nil`: the object layer has been installed.
    fn object_layer_ready(&self) -> bool {
        false
    }
    /// Whether [`MetacacheHost::delete_all`] can run (Go: the `deleteAllStorager` type assertion on `newObjectLayerFn()`).
    fn delete_all_support(&self) -> DeleteAllSupport {
        DeleteAllSupport::NoObjectLayer
    }
    /// Deletes `prefix` of `bucket` on every drive of the object layer (Go `objAPI.(deleteAllStorager).deleteAll`);
    /// only called when [`MetacacheHost::delete_all_support`] answered `Supported`.
    async fn delete_all(&self, ctx: &Ctx, bucket: &str, prefix: &str) {}
    /// Lifecycle, versioning, retention and replication configuration of `bucket` (an unknown bucket has none).
    async fn bucket_listing_meta(&self, ctx: &Ctx, bucket: &str) -> BucketListingMeta {
        BucketListingMeta::default()
    }
    /// Versioning configuration of `bucket`, `None` when it cannot be read.
    async fn bucket_versioning(&self, bucket: &str) -> Option<versioning::Versioning> {
        None
    }
    /// Opens the sealed part checksums of the encrypted objects the listing converts (`ToObjectInfo`); default: opens
    /// nothing, the checksum of an encrypted object stays sealed.
    fn decrypter(&self) -> &dyn s3lite_types::cmd::MetaDecrypter {
        &s3lite_types::cmd::NoDecrypter
    }
    /// `triggerExpiryAndRepl`: applies lifecycle expiry and replication healing to a listed entry; true when the entry
    /// must be skipped (the listing is not versioned and the object is expired).
    fn trigger_expiry_and_repl(&self, ctx: &Ctx, o: &listPathOptions, entry: &mut metaCacheEntry) -> bool {
        false
    }
}

/// The host of a library user or a test: every method is the pre-start default.
pub struct DefaultMetacacheHost;
impl MetacacheHost for DefaultMetacacheHost {}
