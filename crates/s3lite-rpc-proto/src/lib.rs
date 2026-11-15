//! s3lite-rpc-proto (rank R5): the vocabulary of the inter-node REST and grid calls. It is a leaf over the R0/R1
//! crates `s3lite-gostd` and `s3lite-kernel` and holds no behaviour, only the constants, sentinel errors and msgp
//! messages that the clients (`rpc-client`, grid) and the servers (`internode-api`) must agree on bit for bit.
//!
//! # Contract tier
//! Tier 1, frozen inter-node wire contract (owner directive e3280055): every constant below is part of the URL / query
//! string / handler protocol spoken between nodes (also with the Go build), and the message encodings are byte
//! compatible with the Go `msgp` generator output. A change needs a version bump of the corresponding `*RESTVersion`
//! constant and a mixed-cluster test; golden vectors pinning the current values live in `tests/it`.
//!
//! # Public contract
//! Downstream crates import from [`cmd`] (the layered `cmd` namespace; the root crate re-exports every stem
//! with `pub use s3lite_rpc_proto::cmd::<stem>::*;` so the old `crate::cmd::` paths keep resolving). Names keep the Go
//! spelling.
//!
//! * [`cmd::storage_rest_common`]: `storageRESTVersion` (`"v63"`, bumped when the storage API changes),
//!   `storageRESTVersionPrefix` (`"/v63"`), `storageRESTPrefix` (`"/minio/storage"`), the `storageRESTMethod*` route
//!   suffixes (note that `RenameFile` and `ReadFile` share `"/rfile"` and `DstPath` / `DirPath` share `"dpath"`, as in
//!   Go), the `storageREST*` query parameter keys, and the namespace scanner messages [`cmd::nsScannerOptions`] and
//!   [`cmd::nsScannerResp`] (msgp maps with the keys `id`, `m`, `c` and `u`, `f`; nil pointers are msgp nil).
//! * [`cmd::peer_rest_common`]: `peerRESTVersion` (`"v39"`), `peerRESTVersionPrefix`, `peerRESTPrefix`
//!   (`"/minio/peer"`), `peerRESTPath` (`"/minio/peer/v39"`), the `peerRESTMethod*` routes, the `peerREST*` query keys
//!   (`peerRESTBucket` and `peerRESTListenBucket` are both `"bucket"`, as in Go) and `restartUpdateDelay` (250 ms).
//! * [`cmd::lock_rest_server_common`]: the sentinel errors `LockError::Conflict` ("lock conflict"),
//!   `LockError::NotInitialized` ("lock not initialized") and `LockError::NotFound` ("lock not found"); their texts travel to
//!   the peer as error strings.
//! * [`UsageMsgp`]: the codec seam for the usage-cache payload of the scanner messages. The two messages are generic
//!   over the payload types (`nsScannerOptions<C>`, `nsScannerResp<E, C>`) because `dataUsageCache` / `dataUsageEntry`
//!   (the scanner's cache, relocation step R12) still live in the root crate; the root instantiates them with the real
//!   types, so on-wire bytes are those of the Go build. A payload type only has to provide Go's `MarshalMsg` /
//!   `UnmarshalMsg` shape.
//!
//! # Wire behaviour of the scanner messages
//! `MarshalMsg` writes a fixmap with all keys in struct order (`id`, `m`, `c`; `u`, `f`); `UnmarshalMsg` accepts keys in
//! any order, ignores unknown keys, leaves absent keys at their previous value and returns the unread tail. Truncated
//! or corrupt input is an `Err` (never a panic), carrying the field path of the failing key as Go's `msgp.WrappedError`.
//! The serde derives (`id`, `m`, `c`, `u`, `f` renames) serve the JSON / rmp-serde fallbacks of the grid registry.
//!
//! # Panics
//! The decoders of this crate return `Err` on any malformed input and never panic by themselves; constants cannot
//! fail. Two documented limits: (1) a payload codec (`UsageMsgp`) that panics unwinds through `MarshalMsg` /
//! `UnmarshalMsg` to the caller, nothing is caught here; (2) skipping an unknown key whose value nests arrays or maps
//! about 100k levels deep overflows the thread stack inside `s3lite_gostd::vendor::msgp::Skip` (its recursion limit is
//! 100000, far above what a 2 MiB stack can hold), so a hostile peer could abort the process; nesting up to a few
//! thousand levels is fine. That limit belongs to `s3lite-gostd` (reported in the W3 rpc-proto result spec). The crate has no global state
//! beyond the three `SentinelErr` statics and spawns nothing.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
mod prelude;

pub mod cmd;
pub use cmd::UsageMsgp;
