//! s3lite-rpc-client (rank R6): the outbound adapter of the inter-node calls. It holds the *client* halves of the
//! storage, lock, peer and peer-S3 protocols that `s3lite-rpc-proto` defines and that the servers of the root crate
//! (`internode-api`, still `cmd::*_rest_server`) answer; the transports underneath are `s3lite-http` (`internal::rest`,
//! the HTTP/1.1 REST client with its health check) and `s3lite-grid` (the multiplexed websocket RPC).
//!
//! # Contract tier
//! Tier 1 on the wire (owner directive e3280055): the URLs, query keys, grid handler ids, msgp payloads and error texts these
//! clients produce and accept are spoken between nodes (also with the reference build) and are frozen; they are defined in
//! `s3lite-rpc-proto`, `s3lite-types` and `s3lite-grid`, and pinned by the root goldens (`golden_peer_vectors`, storage / peer REST
//! parity). Tier 2 for the Rust surface: the spelling of every type and method is kept so the services crate and the root tests
//! compile unchanged through its `cmd` namespace.
//!
//! # What each client implements
//! | client | implements | transport |
//! |---|---|---|
//! | [`cmd::storage_rest_client::storageRESTClient`] | `ports::storage::StorageAPI` (remote drive; created by `newStorageRESTClient`) | metadata and small-object calls over grid (`storage*RPC` handlers, wire `storageRESTVersion`); bulk and streaming calls (`CreateFile`, `AppendFile`, `ReadFile`, `ReadFileStream`, `DeleteVersions`, `ReadParts`, ...) over REST; `NSScanner`, `ListDir`, `CheckParts` are grid streams |
//! | [`cmd::lock_rest_client::lockRESTClient`] | `dsync::NetLocker` (remote lock server; `newlockRESTClient`) | grid only (`lockRPC*` handlers over the lock grid) |
//! | [`cmd::peer_rest_client::peerRESTClient`] | the peer calls of `the notification hub` (load / delete users, policies, buckets metadata, server info, profiling, trace and listen streams, bandwidth, speed tests, ...) | grid (`*RPC` handlers) with REST for the big or legacy calls (speed tests, netperf, binary update, profiling) |
//! | [`cmd::peer_s3_client::remotePeerS3Client`] | [`cmd::peer_s3_client::peerS3Client`] (`PeerS3Client` of `ports::cluster`): `ListBuckets`, `HealBucket`, `GetBucketInfo`, `MakeBucket`, `DeleteBucket` against one peer | grid (`listBucketsRPC`, `headBucketRPC`, `makeBucketRPC`, ...) |
//!
//! The typed grid handler definitions (`storage*RPC`, `lockRPC*`, the peer `*RPC` and the JSON pools) live here too
//! (`part_00_handlers` of each stem): client and server must agree on handler id and payload types, and the root's server
//! stems use them through the `cmd` namespace.
//!
//! # Online, offline and retry semantics
//! * A REST client (`rest::Client` of `s3lite-http`) is `online`, `offline` or `closed`. With a health check function
//!   set (storage clients created with `healthCheck = true`, and always the peer REST client) a network error
//!   (connection refused or reset, a timeout when the context carries a deadline) or an HTTP 412 answer takes it
//!   offline (`MarkOffline`); while offline every call fails at once with the last error and no request is sent, and a
//!   background task probes the `/health` route with exponential back-off (200 ms .. 30 s) and flips the client back
//!   online on the first answer that is not a network error. A client *without* a health check function never goes
//!   offline: every call dials again and a network error is just that call's error. `Close` makes the client `closed`:
//!   calls fail with "rest client is closed" (the storage client reports it as `DiskNotFound`, the peer client as is) and
//!   the probe stops.
//! * `storageRESTClient::IsOnline` is the REST state **or** the grid connection state; `GetDiskID` and `DiskInfo` answer
//!   `DiskNotFound` while the grid connection is down. Errors of a call are mapped by [`cmd::storage_rest_client::toStorageErr`]:
//!   a network error, a closed client, a disconnected grid and a stale drive become `StorageError::DiskNotFound`, an
//!   "unknown mux handler" answer becomes `InconsistentDisk` (so does a missing handler under a drive's sub-route, answered
//!   "Invalid Handler for type: ..."; the other grid texts `MuxProtoError` / `GridCtxError` / `StreamError` keep their
//!   typed form), `EOF` / `unexpected EOF` become an `UnexpectedEof` io error, and every other peer
//!   answer is mapped back through the typed wire texts (`StorageError`, `PeerError`, `AuthTokenError` of `s3lite-errkit` /
//!   `s3lite-rpc-proto`), so a remote `FileNotFound` is a `FileNotFound` here. Unknown texts stay as plain errors.
//! * The peer REST and peer-S3 clients are *lenient* while the grid connection is not up yet: calls that mutate peer state
//!   (`Load*`, `Delete*`, `ReloadPoolMeta`, `StopRebalance`, `MakeBucket`, `DeleteBucket`) return `Ok` without a request,
//!   `HealBucket` / `GetBucketInfo` answer the zero value, as in the reference (a node that is down is healed by the next full
//!   load). `peerRESTClient::IsOnline` is false while no grid connection object exists (grid not started, or the peer has no grid
//!   host), otherwise the REST health state or the grid state; a peer REST call that fails with a network error is reported as
//!   `errPeerNotReachable`.
//! * Every drive and peer-S3 grid call runs under the deadline `RpcClientEnv::drive_max_timeout` (30 s by default).
//!   There are no automatic retries inside the clients: one call is one request; retry and quorum logic is the caller's
//!   (erasure sets, `S3PeerSys`, dsync).
//! * The lock client answers `false` for a lock conflict or a vanished lock, `LockError::NotInitialized` when the peer's
//!   lock server has not started, and a plain error for any other answer; with no lock grid the client is offline
//!   (`IsOnline() == false`, empty `String()`), it never panics.
//!
//! # Wire versions
//! Storage REST `storageRESTVersion` = `v63`, peer REST `peerRESTVersion` = `v39` (constants of `s3lite-rpc-proto`); the
//! storage URL is `<scheme>://<host><storageRESTPrefix>/<drive path>/<storageRESTVersion>/<method>`, the peer URL `<scheme>://<host><peerRESTPath>/<method>` (prefixes: see `s3lite-rpc-proto`).
//! The grid handler ids come from `s3lite-grid`.
//!
//! # Host
//! No statics moved here. The globals of the reference clients (`globalIsTLS`, `globalInternodeTransport`, the cached node auth
//! token, `globalDriveConfig`, `globalGrid`, `globalLockGrid`, `globalIsDistErasure`) are read through [`RpcClientHost`], which the
//! constructors of the clients take (`newStorageRESTClient`, `newPeerRESTClient`, `newPeerRestClients`, `newPeerS3Client`,
//! `newlockRESTClient`) and the clients keep; the root passes its implementation, tests their own. With [`DefaultRpcClientHost`]
//! the clients behave like a node that has not started: no transport (calls fail with "internode transport is not initialized"), no
//! grid (offline), `http`, 30 s timeout.
//!
//! # What stays in the root crate (extension traits, call syntax unchanged)
//! `newLockAPI` (needs the process-wide local locker), `localPeerS3Client`, `S3PeerSys` and `newPeerS3Clients` (they use the
//! erasure quorum helpers and the local bucket operations), and the peer calls whose payload types are still root types
//! (`peerRESTClientRoot`: metrics, tier stats, lock maps, metacache listing, speed test, service signals).
//!
//! # Panics
//! The clients never panic on peer input: payloads are decoded by the generated msgp codecs (they return `Err` on corrupt
//! input), error texts are matched, never parsed. The one deliberate unwrap-free rule is that a missing environment piece is
//! an error value. Panics inside user callbacks (`NSScanner` update sinks, `Trace` / `Listen` channels) are those of the
//! caller's closures and propagate to the task that runs them; the REST health probe task survives a panicking probe
//! (see `s3lite-http`).
#![warn(unused_must_use)]
pub mod prelude;
pub mod env;
pub mod gob;
pub mod logging;
pub mod cmd;
pub mod restore_capability;
pub use restore_capability::*;

pub use env::{DefaultRpcClientHost, RpcClientHost};

pub(crate) use s3lite_admin_types as admin_types;
pub(crate) mod internal {
    pub use s3lite_dsync as dsync;
    pub use s3lite_http::internal::{http, rest};
    pub use s3lite_kernel::domain::kernel::cachevalue;
    pub use s3lite_kernel::internal::{bucket, ioutil};
    pub use s3lite_logger::internal::logger;
    pub use s3lite_grid::internal::grid;
}
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::net;
    
}

#[cfg(test)]
mod env_defaults_tests;

#[cfg(test)]
#[path = "rpc_support_tests.rs"]
mod rpc_test_support;
#[cfg(test)]
mod lock_tests;
#[cfg(test)]
mod restore_capability_tests;
#[cfg(test)]
mod peer_s3_tests;

#[cfg(test)]
mod transport_tests;
