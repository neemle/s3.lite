//! s3lite-erasure (rank R6): the erasure-coded object engine. It turns a set of drives (`StorageAPI` ports) into the
//! object store of the server: Reed-Solomon coded shards with bitrot protection, quorum decisions over per-drive
//! answers, and the `format.json` that fixes the drive layout. It depends only on lower ranks (`s3lite-types`,
//! `s3lite-ports` and the R0..R5 crates); the drives, the grid client and the services it reacts to (bucket metadata,
//! versioning, lifecycle, replication, notifications, the heal and MRF queues) reach it through [`env::EngineHost`].
//!
//! The object and pool engine built on these primitives (`erasure_object`, multipart, healing, sets, server pools,
//! decommission, rebalance, the listing halves) is one strongly connected group with the bucket-level services and lives
//! in `s3lite-services` (W5), which also installs this crate's environment (`s3lite_services::envs`).
//!
//! # Contract tier
//! Tier 1 for everything that reaches a disk or the wire: the shard file layout (`part.N` files of streaming-bitrot
//! blocks `HighwayHash256 || data`), the xl.meta erasure fields the quorum code reads, and `format.json` (V1 -> V2 ->
//! V3
//! migration included). The Go-ported golden tests of the root crate read volumes written by the Go server through this
//! crate and must stay green. The Rust API is tier 2: it keeps the Go shape (`&Ctx` first, `anyhow::Result`, Go method
//! spelling).
//!
//! # Public contract (phase 1: the leaf primitives)
//! * [`cmd::NewErasure`] / [`cmd::Erasure`]: Reed-Solomon geometry (`EncodeData`, `DecodeDataBlocks`,
//!   `DecodeDataAndParityBlocks`, `ShardSize`, `ShardFileSize`, `ShardFileOffset`) and the streaming `Encode`
//!   (reads the
//!   source in blocks, writes one shard per writer, enforces the write quorum), `Decode` (serves a byte window from
//!   `parallelReader`s, skipping lost or corrupt shards; a decodable read that met a missing or corrupt shard
//!   returns the
//!   data **and** `FileNotFound` / `FileCorrupt` so the caller can queue a heal) and `Heal` (rebuilds the shards of the
//!   writers that are present). A coder is refused for zero data shards, more than 256 shards and a non-positive block
//!   size.
//! * [`cmd::newBitrotWriter`] / [`cmd::newBitrotReader`]: per-shard files protected by bitrot. HighwayHash256S is the
//!   streaming layout (a 32-byte hash before every shard block, verified on every `ReadAt`; a mismatch is
//!   `FileCorrupt`);
//!   the other algorithms hash the whole file and are verified against the sum kept in xl.meta. The self tests
//!   ([`cmd::bitrotSelfTest`], [`cmd::erasureSelfTest`]) abort start-up when a coder or hash produces a wrong value.
//! * Quorum arithmetic ([`cmd::reduceErrs`], `reduceReadQuorumErrs`, `reduceWriteQuorumErrs`, `commonTime`,
//!   `commonETag`,
//!   `commonParity`, `objectQuorumFromMeta`, `findFileInfoInQuorum`, `listOnlineDisks`, ...): pure functions over the
//!   per-drive answers, with the Go tie-break rules (success wins a tie, the ignored-error list never votes).
//! * `format.json` ([`cmd::formatErasureV3`] and friends): creation (`newFormatErasureV3`, `initFormatErasure`),
//!   load and
//!   save on a drive, quorum selection over all drives, cross-checks, and `formatErasureMigrate` (V1 and V2 files are
//!   rewritten to V3, the V2 multipart tree is moved to `.minio.sys/tmp/.trash`).
//!
//! # Host (what the engine needs from the process)
//! Statics and services do not move into the crate. [`env::EngineHost`] lists exactly what the engine needs and the
//! functions that need a service take it as an argument; there is no installer (the caller owns the host).
//! [`env::DefaultEngineHost`] answers with the value the static has before the server starts, so the crate works as a
//! library and in its own tests.
//!
//! | group | methods | taken by |
//! |---|---|---|
//! | config values | `drive_max_timeout` | `newBitrotWriter` (as a `Duration`) |
//! | storage adapters (engine hooks) | `new_storage_api`, `rename_all` | `initStorageDisksWithErrors`, `formatErasureMigrate` |
//! | heal service (engine hook) | `save_healing_tracker` | `saveFormatErasure`, `fixFormatErasureV3` |
//!
//! The Go sources are `globalDriveConfig` (config), `newStorageAPI` (the local `xlStorage` or the grid storage client:
//! sibling crates of the same rank, so the engine cannot link them), `renameAll` of the drive's reliable rename and
//! `healingTracker.save`. `globalBytePoolCap` is not a host value: only the engine uses it, so the shared
//! shard-buffer pool is a value of the object layer (`ObjectLayerDeps::byte_pool` in the services crate) that the coders
//! carry ([`cmd::Erasure::with_pool`]) and the streaming writers take ([`cmd::ShardIo`]); a bare [`cmd::NewErasure`] has a
//! small default pool ([`cmd::defaultBytePool`]).
//!
//! # Panics
//! No call panics on bad input from the caller or from a drive: a damaged `format.json`, a nonsense erasure geometry or
//! a corrupt shard is an error. The panics that remain are programming errors (`formatErasureV3::Clone` of a value that
//! cannot be serialized).
//!
//! # Back references
//! None to the root crate. Names the stems used from other `cmd` stems come from the lower crates through the private
//! `use` lines of [`cmd`] (technique E3 of the split plan) or from the crate-private `support` module.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
pub mod env;
pub mod cmd;
pub(crate) mod support;

// Go-io adapter macros live in the gostd crate; the moved stems keep their `crate::impl_io_*!` paths.

// Layered seam (technique E1 of the split plan): the moved stems keep their `crate::vendor::..`, `crate::internal::..`,
// `crate::madmin` paths; these private re-exports resolve them to the lower crates.
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_madmin as madmin;
pub(crate) mod internal {
    pub use s3lite_bucket_rules::internal::bucket;
    pub use s3lite_config::internal::config;
    pub use s3lite_crypto::internal::crypto;
    pub use s3lite_crypto::internal::kms;
    pub use s3lite_dsync as dsync;
    pub use s3lite_hash::internal::etag;
    pub use s3lite_hash::internal::hash;
    pub use s3lite_http::internal::handlers;
    pub use s3lite_http::internal::http;
    pub use s3lite_http::internal::rest;
    pub use s3lite_kernel::domain::kernel::{amztime, arn, bpool, cachevalue, color, lsync, once, pubsub, ringbuffer};
    pub use s3lite_kernel::internal::{init, ioutil, net};
    pub use s3lite_logger::internal::logger;
    pub use s3lite_logger::internal::store;
    pub use s3lite_sysio::{disk, lock, mountinfo};
}
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::{ellipses, net, randreader, set, trie, url, wildcard, workers, xtime};
    pub use s3lite_kernel::pkg::{env, os, sync};
}
pub(crate) use s3lite_kernel::domain;
