//! s3lite-ports (rank R5): the traits the object-store core owns, with the request / option vocabulary their
//! signatures mention. It is the "ports" half of the ports-and-adapters split: the engine (erasure, xl-storage, rpc
//! clients), the IAM stores and the tier backends implement these traits, the application and inbound crates consume
//! them, and nothing here knows an implementer. The crate depends only on lower ranks (`s3lite-types` and the R0..R4
//! crates); it holds no process-wide state and spawns nothing.
//!
//! # Contract tier
//! Tier 2, internal Rust contract (owner directive e3280055): the trait signatures keep their Go shape for now (`&Ctx`
//! first, `Result<T>` = `anyhow`, Go method spelling), so every implementer and caller of the root crate compiles
//! unchanged. Wire formats are not defined here; the msgp codecs of the option structs (`BucketOptions`,
//! `MakeBucketOptions`, `ExpirationOptions`, `WalkOptions`, `healingTracker`) are byte compatible with the Go build and
//! are pinned by `tests/it/codecs.rs`.
//!
//! # Public contract
//! Downstream crates import from [`ports`] (one module per port family) and from [`cmd`] (the layered `cmd` namespace of
//! this crate; the application crate `s3lite-services` re-exports every module with `pub use s3lite_ports::ports::<m>::*;` /
//! `pub use s3lite_ports::cmd::<stem>::*;`, so all old `crate::ports::` and `crate::cmd::` paths keep resolving).
//!
//! | port (module) | trait | implementers today (all in the root crate unless noted) |
//! |---|---|---|
//! | [`ports::object`] | [`ports::object::ObjectLayer`] | `erasureServerPools` (the only implementer); blanket forwarding impls for `Arc<T>` and `&T` live in [`cmd::object_api_interface`] |
//! | [`ports::storage`] | [`ports::storage::StorageAPI`] | `xlStorageDiskIDCheck` (local drive, wraps `xlStorage`), `storageRESTClient` (remote drive) |
//! | [`ports::locking`] | [`ports::locking::RWLocker`] (Go `RWLocker`, the namespace locker handed out by `ObjectLayer::NewNSLock`) | `localLockInstance`, `distLockInstance` |
//! | [`ports::locking`] | `NetLocker` (defined in `s3lite-dsync`, re-exported) | `localLocker`, `lockRESTClient`; fakes in the dsync tests |
//! | [`ports::iam`] | [`ports::iam::IAMStorageAPI`] | `IAMObjectStore`, `IAMEtcdStore` |
//! | [`ports::iam`] | [`ports::iam::IamConfigWatcher`] (watching half, reached through `IAMStorageAPI::as_watcher`) | `IAMEtcdStore` |
//! | [`ports::tier`] | [`ports::tier::WarmBackend`] | `warmBackendS3`, `warmBackendAzure`, `warmBackendGCS`, `warmBackendRemote` |
//! | [`ports::events`] | `EventTarget`, `TargetStore` (defined in `s3lite-notify`), `Store` / `StoreTarget` (defined in `s3lite-logger`), `LambdaTarget` | the notification targets of `s3lite-notify`; `QueueStore` |
//! | [`ports::logging`] | `LogSink` (defined in `s3lite-logger`) | the targets of `s3lite-logsink` |
//! | [`ports::kms`] | `KMS` facade (the private `conn` trait of `s3lite-crypto` is not nameable from outside) | `s3lite-crypto` (KES, MinKMS, static key) |
//! | [`ports::dns`] | `DnsStore` (the `dns::Store` trait of `s3lite-etcd`) | `CoreDNS`, `OperatorDNS` in `s3lite-etcd` |
//! | [`ports::context`] | `Ctx` (the request context of `s3lite-ctx`) | not a trait |
//!
//! `ports::cluster` (`PeerS3Client`, `PeerClient`, `NotificationSys`) is *not* in this crate: those three are still
//! concrete structs of the root crate (the planned `PeerClient` / `PeerS3Client` traits do not exist yet), so the module
//! stays a root-only re-export file. The planned ports `SystemObjectStore`, `ConfigStore` and `RemoteTarget` of the
//! split plan have no trait yet either; the object-store variants of the config and the replication target are still
//! free functions of the root crate.
//!
//! ## What else lives here
//! * Request / option vocabulary of the traits ([`cmd::object_api_interface`]): `ObjectOptions` and `TransitionOptions`
//!   with their inherent helpers (`SetReplicaStatus`, `SetDeleteReplicationState`, `PutReplicationState`,
//!   `isVersionPurge`, `deleteAllInvalid`, `TransitionOptions::isZero`, in [`cmd::object_options_impls`]), `WalkOptions`,
//!   `ExpirationOptions`, `MakeBucketOptions`, `DeleteBucketOptions`, `BucketOptions`, the callback aliases
//!   (`CheckPreconditionFn`, `EvalMetadataFn`, `EvalRetentionBypassFn`, `GetObjectInfoFn`) and the argument structs of
//!   [`ports::object`] (`ObjectRef`, `BucketPrefix`, `UploadRef`, `PartRef`, `CopySpec`, `ListObjectsArgs`, ...) and
//!   [`ports::storage`] (`StoragePath`, `RenameMove`, `VersionLoc`, `FileSlice`, `FileSource`, `NSScannerOpts`, ...).
//! * [`cmd::engine_vocab`]: `restoreOwner` and `restoreRequestStatus` (the result of `ObjectLayer::restoreRequest`),
//!   `deleteAllMatch` / `deleteAllResult`, the replica content guard types, `objectMetaEncryptFn`, `objectLockState` and
//!   `SRBucketDeleteOp` (an option of `DeleteBucketOptions`). Data and pure helpers only.
//! * [`cmd::healing_tracker`]: `healingTracker`, the value `StorageAPI::Healing` returns, with its accessors and msgp
//!   codec ([`cmd::background_newdisks_heal_ops_gen`]). The persistence half (`update`, `save`) needs the process-wide heal
//!   state and stays in the root crate as the extension trait `healingTrackerPersist`.
//! * [`cmd::iam_cache`]: `iamCache` (what `IAMStorageAPI::cacheLock` guards) with its four inherent impl blocks, the
//!   `iamMappingLoader` trait and the context keys of the IAM replication protocol.
//! * [`cmd::warm_backend`]: `WarmBackendGetOpts`, `remoteVersionID`, `tierOp` / `tierPermErr`, and `checkWarmBackend`, the
//!   probe that checks a tier's privileges with a put / get / remove round trip.
//!
//! # Interface-segregation plan (not done yet)
//! `ObjectLayer` has 49 methods, which no caller needs entirely and which no fake can implement cheaply. The split keeps
//! every method name and signature and only regroups them, so it is mechanical when the engine crate exists
//! (`erasureServerPools` then implements all of them, callers ask for the narrowest `Arc<dyn ...>`):
//!
//! | planned trait | methods |
//! |---|---|
//! | `ObjectIO` | `GetObjectNInfo`, `PutObject`, `GetObjectInfo`, `CopyObject`, `PutObjectMetadata`, `PutObjectTags`, `GetObjectTags`, `DeleteObjectTags` |
//! | `ObjectDelete` | `DeleteObject`, `DeleteObjects` |
//! | `BucketOps` | `MakeBucket`, `GetBucketInfo`, `ListBuckets`, `DeleteBucket` |
//! | `ListingOps` | `ListObjects`, `ListObjectsV2`, `ListObjectVersions`, `Walk` |
//! | `MultipartOps` | `ListMultipartUploads`, `NewMultipartUpload`, `CopyObjectPart`, `PutObjectPart`, `GetMultipartInfo`, `ListObjectParts`, `AbortMultipartUpload`, `CompleteMultipartUpload` |
//! | `TieringOps` | `TransitionObject`, `RestoreTransitionedObject`, `restoreRequest`, `DecomTieredObject` |
//! | `HealOps` | `HealFormat`, `HealBucket`, `HealObject`, `HealObjects`, `CheckAbandonedParts`, `Health` |
//! | `TopologyInfo` | `BackendInfo`, `Legacy`, `StorageInfo`, `LocalStorageInfo`, `SetDriveCounts`, `GetDisks`, `NSScanner` |
//! | `NamespaceLocks` | `NewNSLock`, `NewObjectNSLock`, `lockObjects`, `prepareCopyObject` |
//! | `Lifecycle` | `Shutdown`, `as_any` (to disappear with the `.(*erasureServerPools)` type assertions) |
//!
//! `StorageAPI` splits the same way into drive identity / health (`String`, `IsOnline`, `LastConn`, `IsLocal`,
//! `Hostname`, `Endpoint`, `Close`, `GetDiskID`, `SetDiskID`, `Healing`, `DiskInfo`, `GetDiskLoc`), volumes, metadata
//! (`DeleteVersion(s)`, `WriteMetadata`, `UpdateMetadata`, `ReadVersion`, `ReadXL`, `RenameData`), files, and the scanner /
//! walker (`NSScanner`, `WalkDir`). The two traits that return handles to their store (`IAMStorageAPI::cacheLock`,
//! `RWLocker`) stay as they are.
//!
//! # Panics
//! The traits define no panicking behaviour. The helpers of this crate do not panic on their inputs: the msgp decoders return
//! `Err` on truncated or malformed input, `checkWarmBackend` maps every backend error to a value, `restoreOwner::release`
//! runs its unlock exactly once even when called repeatedly or from several threads; a panicking unlock reaches the caller
//! and does not poison the owner (a later release retries). `healingTracker::update_prepare` and
//! `delete` unwrap `disk`, which `initHealingTracker` / `loadHealingTracker` always set; a hand-built tracker without a
//! disk panics there (documented, pre-existing).
//!
//! # Back references
//! None to the root crate: the crate has no `crate::cmd::*` glob import in `ports/*` (explicit imports from `s3lite-types`
//! and `s3lite-kernel` only) and no global. The `cmd` stems of this crate keep Go's `use super::*` and find lower names
//! through the private `use` lines of [`cmd`] (technique E3 of the split plan). Where a moved item used a global it takes a
//! parameter now: `iamCache::updateUserWithClaims` receives the claims extractor (it reads the site replication state of the
//! process), and `newWarmBackend`, which instantiates the concrete tier adapters and logs through the global context, stayed
//! in the root crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
pub mod ports;
pub mod cmd;

// Layered seam (technique E1 of the split plan): the moved stems keep their `crate::vendor::..`, `crate::internal::..`,
// `crate::madmin`, `crate::s3_client` paths; these private re-exports resolve them to the lower crates.
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_madmin as madmin;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) mod internal {
    pub use s3lite_bucket_rules::internal::bucket;
    pub use s3lite_config::internal::config;
    pub use s3lite_crypto::internal::crypto;
    pub use s3lite_hash::internal::hash;
    pub use s3lite_http::internal::http;
    pub use s3lite_kernel::internal::ioutil;
}
pub(crate) use s3lite_kernel::domain;
