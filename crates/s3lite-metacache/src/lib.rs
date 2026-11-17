//! s3lite-metacache (rank R6): the object-listing cache engine, the data half of ListObjects / ListObjectVersions.
//!
//! A listing walks every drive of an erasure set, merges the per-drive sorted streams into one sorted stream of
//! [`metaCacheEntry`](cmd::metaCacheEntry) values, filters it by the request (prefix, delimiter, marker, deleted entries,
//! limit) and, so that the next page does not walk the drives again, saves the merged stream as S2 compressed blocks under
//! the system bucket. This crate owns everything about that which does not need the engine: the listing options and their
//! continuation markers, the entry type with its ordering, resolution and k-way merge, the cache stream reader and writer,
//! the cache state with its lifecycle, the per-bucket index and the manager. The engine (`erasureObjects`,
//! `erasureServerPools`) and the local drive (`xlStorage::WalkDir`) call into it.
//!
//! # Contract tier
//! * Tier 1 (frozen, owner directives ef978715 / e3280055): the persisted cache stream and the msgp maps that travel between
//!   nodes: [`cmd::metacache`] (13 short keys) and [`cmd::listPathOptions`] (19 keys), see *Formats*. The Go build writes and
//!   reads the same bytes; the golden stream `tests/fixtures/go_golden/cmd/testdata/metacache.s2` is read and rewritten by
//!   `tests/it/stream.rs` here and by `tests/golden_metacache_s2.rs` of the root crate.
//! * Tier 2 (internal Rust contract): everything else keeps its Go shape (`&Ctx` first, `anyhow` results, Go method
//!   spelling) so the engine and the handlers of the root crate compile unchanged.
//!
//! # Where things live
//! The services and api crates reach it through `use s3lite_metacache::cmd::*;` in their layered `cmd` namespace, so every old `crate::cmd::` path
//! still resolves there; [`cmd`] is the layered `cmd` namespace of this crate (technique E3 of the workspace split plan).
//!
//! | stem | content |
//! |---|---|
//! | `cmd::metacache` | `metacache` (one cache: id, bucket, root, status, times), `scanStatus`, the age limits, `keepAlive`, `delete` |
//! | `cmd::metacache_bucket` | `bucketMetacache` (the caches of one bucket indexed by id and by root) |
//! | `cmd::metacache_manager` | `metacacheManager` (one per object layer, built over a host), `checkMetacacheState` |
//! | `cmd::metacache_entries` | `metaCacheEntry`, `metaCacheEntries(Sorted)`, `resolve`, `mergeEntryChannels*` |
//! | `cmd::metacache_stream` | `metacacheWriter`, `metacacheReader`, `metacacheBlockWriter`, the S2 stream constructors |
//! | `cmd::metacache_set` | `listPathOptions` (filter, `gatherResults`, block lookups), `metacacheReader::filter`, `listPathRaw`, `ioPipe` |
//! | `cmd::metacache_marker` | `encodeMarker` / `parseMarker` |
//! | `cmd::metacache_gen`, `cmd::metacache_set_gen` | the msgp codecs of `metacache` and `listPathOptions` |
//!
//! Stayed in the root crate (an `impl` block of an engine type cannot cross a crate boundary): the `erasureObjects` half of
//! `metacache-set.go` (`streamMetadataParts`, `listPath`, `saveMetaCacheStream`; stem `cmd::metacache_set`, which re-exports
//! this crate's part), the `erasureServerPools` half (`listPath` entry point, merge resolver, `triggerExpiryAndRepl`; stem
//! `cmd::metacache_server_pool`) and `xlStorage::WalkDir` (stem `cmd::metacache_walk`, goes with the xl-storage crate). They
//! reach this crate through the stems above and the hooks below.
//!
//! # Hooks the root hands in
//! * [`MetacacheHost`]: what the cache reads from the running server (debug switch, object layer readiness, whole-prefix
//!   delete through the erasure pools, the bucket configuration of a listing, the lifecycle and replication trigger of the
//!   filter). Statics do not move: the composition code builds the manager over a host
//!   ([`cmd::metacacheManager::new`]) and puts the same host into the listing options (`listPathOptions::host`, never
//!   sent over the wire); [`DefaultMetacacheHost`] answers the pre-start defaults (no debug output, no object layer, no
//!   bucket configuration, no expiry action), so the crate is usable and testable alone.
//! * [`MetacachePeer`]: the node that owns a listing cache (`UpdateMetacacheListing`, `GetMetacacheListing`). The root
//!   implements it for `peerRESTClient`; the local node is the manager itself ([`cmd::metacacheManager::local_peer`]).
//! * [`cmd::ListingSet`]: the engine set that produced an unresolved walk entry is carried as an opaque `Arc<dyn Any>`; the
//!   engine downcasts it back. The cache only tests its presence.
//!
//! # Listing semantics
//! * **Entries** are sorted by name in byte order. A directory entry has a trailing slash and no metadata; an object has the
//!   xl.meta of the drive as metadata; an entry whose `listingSet` is set is an unresolved walk entry that only the engine
//!   can turn into an object (it is never written to a stream).
//! * **Filtering** (`listPathOptions::shouldSkip`) drops, in this order: directories unless `IncludeDirectories` (and, unless
//!   `Versioned`, object directories whose latest version is a delete marker); names before `Marker`; names outside `Prefix`;
//!   with a `Separator`, directories with no separator below the prefix; for a non-recursive listing everything that is not a
//!   direct child; delete markers unless `InclDeleted`; all-free-version entries when `InclDeleted`; and what the env's
//!   lifecycle/replication hook expires. `Limit` stops the listing; reaching it with more entries behind is not EOF,
//!   exhausting the input is.
//! * **Delimiter** (`metaCacheEntriesSorted::fileInfos`, `fileInfoVersions`): every object or directory below the first
//!   separator after the prefix collapses into one common prefix; versions are listed newest first and the version marker
//!   only applies to the first object.
//! * **Merge** (`mergeEntryChannels`): inputs must be sorted. Equal names collapse; the versions of one object are merged by
//!   read quorum (a version survives when that many drives list it); an object beats a directory of the same name when the
//!   object comes first; an entry that goes backwards is dropped; a pending entry needs a resolver; an input's terminal error
//!   is returned when that input ends.
//! * **Resolve** (`metaCacheEntries::resolve`): one name across drives: a directory needs the directory quorum, objects that
//!   agree are returned as is, a disagreement is merged by object quorum and re-serialized, no readable entry is `None`.
//! * **Markers** (`listPathOptions::encodeMarker`): `name[minio_cache:v2,id:<id>,p:<pool>,s:<set>]` resumes a cache,
//!   `name[minio_cache:v2,return:]` asks for a new one. A malformed tag is a plain name (see *Findings*).
//!
//! # Cache lifecycle
//! A listing without a usable cache creates one (`listPathOptions::newMetacache`, status `scanStateStarted`) on the node that
//! hash-owns the bucket and prefix; the walking node saves blocks (`block-N.s2` under `buckets/<bucket>/.metacache/<id>/`,
//! `metacacheBlockSize` = 5000 entries each) and reports progress; every client of the listing keeps the cache alive
//! (`metacache::keepAlive`, every `metacacheMaxClientWait / 10` = 18 s). Status moves `started -> success | error` only
//! (`metacache::update`); a started scan whose client was not seen for 3 minutes (`metacacheMaxClientWait`) or that did not
//! report for a minute (`metacacheMaxRunningAge`) is dropped. The manager cleans every bucket once a minute
//! (`bucketMetacache::cleanup`): caches that are not worth keeping (`metacache::worthKeeping`), with a mismatching id or
//! bucket, or beyond `metacacheMaxEntries` (5000) per bucket are deleted from the drives. A deleted bucket's recent caches
//! are kept in the manager's trash (answering "Bucket deleted") for the clients still polling.
//!
//! # Formats
//! * **Stream** (S2 stream, byte compatible with klauspost/compress/s2; msgp elements): version (uint, 2; 1 is still read),
//!   then per entry `true`, name (string, directories end with `/`), metadata (bin, empty for directories), then `false`. A
//!   stream that ends before the `false` is truncated (`unexpected EOF`). An empty listing writes no bytes at all.
//! * **Cache state** (`metacache`): msgp map of 13: `end st lh u b flt id err root fnf stat rec v` (times as msgp
//!   timestamps), also serde/JSON with the same names. Sent between nodes by the peer REST calls.
//! * **List options** (`listPathOptions`): msgp map of 19 with the Go field names (`ID Bucket BaseDir Prefix FilterPrefix
//!   Marker Limit AskDisks InclDeleted Recursive Separator Create IncludeDirectories Transient Versioned V1 StopDiskAtLimit`,
//!   then `pool`, `set`); the bucket configuration is local and never sent.
//! * **Block index**: block `n` is described by the JSON metadata key `x-s3lite-internal--metacache-part-<n>` of the cache's
//!   first object (`{"f": first, "l": last, "eos": true}`, `eos` only on the last block).
//!
//! # Panics
//! No input panics: every decoder returns `Err` on truncated or corrupt input (tested for every prefix and single-byte
//! corruption), declared lengths are not trusted for allocation, and the env/peer hooks have safe pre-start answers. What
//! remains are programmer errors of callers (a `metacacheBlockWriter` callback that panics unwinds its task).
//!
//! # Findings (behaviour pinned by tests, or fixed here)
//! * Fixed: `parseMarker` panicked on a client marker with an unterminated or reversed cache tag (`x[minio_cache:v2`); it is a
//!   plain name now. Fixed: `metaCacheEntries::resolve` dereferenced a null pointer (undefined behaviour in Rust, a nil
//!   dereference in Go) for a group with quorum 0 and no readable entry; it answers `None`. Hardened: stream readers allocate
//!   at most what the stream really holds, not what a corrupt header claims (up to 4 GiB).
//! * Pinned Go parity quirks: `metacache::worthKeeping` keeps failed caches older than five minutes and drops fresh ones
//!   (inverted); the over-limit cleanup removes the most recently handed out idle caches and keeps the oldest;
//!   `metaCacheEntriesSorted::merge` places the other list's entry first for equal names with different metadata, caps nothing
//!   beyond the interleave and drops the tail for limit 0; the block writer names the second entry of every block after the
//!   first as its `First` (so `pastPrefix` can wrongly report a block as past a prefix it starts with); the merge emits an
//!   object after the same-named directory when the directory comes from a lower drive index.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
pub mod host;
pub mod peer;
pub mod cmd;
pub use host::{BucketListingMeta, DefaultMetacacheHost, DeleteAllSupport, MetacacheHost};
pub use peer::{MetacachePeer, MetacachePeerRef};

// Layered seam (technique E1 of the split plan): the moved stems keep their `crate::vendor::..`, `crate::internal::..`
// paths; these private re-exports resolve them to the lower crates.
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_madmin as madmin;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) mod internal {
    pub use s3lite_bucket_rules::internal::bucket;
    pub use s3lite_config::internal::config;
    pub use s3lite_crypto::internal::crypto;
    pub use s3lite_hash::internal::hash;
    pub use s3lite_http::internal::http;
    pub use s3lite_kernel::domain::kernel::{bpool, color};
    pub use s3lite_kernel::internal::ioutil;
    pub use s3lite_logger::internal::logger;
}
pub(crate) mod pkg {
    pub use s3lite_config::pkg::console;
    pub use s3lite_kernel::domain::kernel::{ellipses, net, set, wildcard};
    pub use s3lite_kernel::pkg::env;
}
pub(crate) use s3lite_kernel::domain;
