//! s3lite-madmin: the management API vocabulary of s3.lite (the madmin-go v3 wire DTOs) and the admin REST client.
//! Rank R2: the crate depends only on `s3lite-gostd`, `s3lite-kernel`, `s3lite-sio` and `s3lite-s3client`.
//!
//! # Public contract
//!
//! Names are frozen: ported application code uses them as spelled here, through the re-export of `s3lite-services`
//! (`s3lite_services::madmin` and `s3lite_api::madmin` are this crate). Every item below is reachable at the crate root unless a module is named.
//!
//! | Area | Items |
//! |---|---|
//! | Wire DTOs | ~250 `serde` structs and string/bit-mask newtypes, grouped like the Go package: accounts and buckets (`AccountInfo`, `BucketAccessInfo`), users, groups, service accounts and policy associations (`UserInfo`, `GroupDesc`, `AddServiceAccountReq`, `PolicyAssociationReq`, ...), server and storage info (`InfoMessage`, `ServerProperties`, `Disk`, `BackendDisks`), health info and node collectors, heal (`HealOpts`, `HealResultItem`, `BgHealState`), batch jobs, bucket targets and quotas (`BucketTarget`, `ARN`, `ParseARN`, `BucketQuota`), tiers (`TierConfig`, `TierType`), site replication (`PeerInfo`, `SRInfo`, `SRStatusInfo`, `SRMetric`, `ProxyMetric`, ...), metrics (`RealtimeMetrics`, `Metrics`, every family with a `Merge`), trace (`TraceType`, `TraceInfo`, `ServiceTraceOpts`), perf and speedtest results, KMS and IDP configuration |
//! | Wire helpers | [`gomap::GoMap`] (Go map: `nil` is `null`, a made map is `{}`, keys are written sorted), `null_if_empty_vec` / `vec_null_ok`, `madmin_rawjson` (`json.RawMessage`), `go_duration` / `madmin_duration_ns` (Go durations are integer nanoseconds), `go_bytes` (base64), `go_systime` (RFC 3339) |
//! | Admin client | [`client`]: `New` / `NewWithOptions` build an [`client::AdminClient`] (`ServerInfo`, the site replication peer calls `SRPeer*` / `SRStateEdit` / `SRMetaInfo`, the generic `ExecuteMethod`); requests go to `/minio/admin/v3/..` signed with Signature V4 (service `s3`) through `reqwest`; a non-200 answer is a [`client::ErrorResponse`] inside the returned `anyhow::Error` (`httpRespToErrorResponse` parses JSON, XML and plain bodies). [`client::AnonymousClient`] probes `/minio/health/{live,ready}` of many servers concurrently (`Alive`) |
//! | Password protected payloads | `EncryptData` / `EncryptDataWith` / `DecryptData` / `IsEncrypted`: salt, algorithm id, nonce and a DARE stream (`s3lite-sio`), key derivation argon2id (AES-256-GCM or ChaCha20-Poly1305) or PBKDF2 (FIPS) |
//! | Node collectors | `GetCPUs`, `GetOSInfo`, `GetMemInfo`, `GetPartitions`, `GetProcInfo`, `GetSysConfig`, `GetSysServices`, `GetSysErrors`, `GetNetInfo`, `getCPUFreqStats`: read `/proc`, `/sys`, `/etc` and issue ethtool ioctls of the machine they run on (Linux only); a failing source is reported in the `NodeCommon.Error` field of the result, never as a panic |
//! | Small helpers | `kernel::{VersionFromRelease, CurrentKernelVersion, OldKernelVersion}`, `logger::{log, audit}` entries and `LogMask` / `LogKind`, `SanitizeValue`, `HasSpace`, `GetTargetUpdateOps`, `GetSREntityType` |
//! | Not implemented | [`estream`]: the encrypted multi-stream container; every write returns an error that says so (the inspect API fails cleanly) |
//!
//! # Wire rules
//!
//! * JSON keys are the contract with existing management clients. The owner decision of 2026-11-14 moves management
//!   to a versioned REST API (`/api/v1`) of our own and keeps the madmin wire only while it costs nothing, so the
//!   `serde` tags are tier 2: they stay stable here, and the new API will not reuse these DTOs.
//! * Rust field names are free to change, the names on the wire are not (`tests/it/dto_roundtrip.rs` round-trips every
//!   DTO, `tests/it/sr_json_diff.rs` compares site replication shapes with fixtures produced by the Go build).
//! * A Go `nil` slice or map is `null` on the wire and reads back as the empty value (`GoMap`, `ser_vec_nil`).
//! * Legacy product spellings that are part of the wire (a tier section name, environment variable maps, access key
//!   fields, ARNs, the admin URL prefix, a config header) are listed in `arch/legacy_names_allowlist.txt`.
//!
//! # Global state and platform notes
//!
//! The only process-wide state is `client::MaxRetry` (an atomic that the client reads per request) and the
//! never-freed strings of unknown enum values read from the wire (`BatchJobType`, `ItemState`, `ProfilerType`: a
//! handful of bytes per distinct value). The collectors are compiled for Linux (`libc`, procfs paths); their unit
//! tests read fixture trees (`info/sysroot.rs`), their integration tests the real machine.
//!
//! # Moved here from the monolith
//!
//! `ProxyMetric` (with its msgp codec) used to live in `cmd::bucket_replication_metrics`; the site replication DTO
//! `ReplProxyMetric` converts from it, so the type moved down and `cmd` re-exports it. `NetDevLine` lives in
//! `s3lite-kernel` and is re-exported by `metrics`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Lower crates this crate consumes; the moved files keep their `crate::domain::kernel::..`, `crate::vendor::..`,
// `crate::internal::ioutil`, `crate::pkg::set`, `crate::sio::..`, `crate::s3_client::..` paths.
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) use s3lite_sio as sio;
pub(crate) mod internal {
    pub use s3lite_kernel::domain::kernel::pubsub;
    pub use s3lite_kernel::internal::ioutil;
}
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::set;
}
mod prelude;

pub mod account;
pub mod batch;
pub mod bucket_targets;
pub mod client;
pub mod config_consts;
pub mod encrypt;
pub mod estream;
pub mod gomap;
pub mod heal;
pub mod idp;
pub mod info;
pub mod kernel;
pub mod kms;
pub mod logger;
pub mod metrics;
pub mod misc;
pub mod perf;
pub mod site_replication;
pub mod sites;
pub mod tier;
mod tier_msgp;
pub mod trace;
pub mod users;
pub use account::*;
pub use batch::*;
pub use bucket_targets::*;
pub use config_consts::*;
pub use encrypt::*;
pub use heal::*;
pub use idp::*;
pub use info::*;
pub use kms::*;
pub use metrics::*;
pub use misc::*;
pub use perf::*;
pub use site_replication::*;
pub use sites::*;
pub use tier::*;
pub use trace::*;
pub use users::*;
