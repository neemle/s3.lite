//! s3lite-grid (rank R6): the inter-node RPC transport of the cluster. It is the port of the package `internal/grid`: one
//! long-lived websocket connection per node pair carries every internode call (storage, lock, peer, bootstrap) as multiplexed
//! requests. The crate is infrastructure: it moves bytes between nodes and knows no business behaviour. The services that own a
//! call register their handler (see "Handler registration") and call through the typed handler objects; the transport never names
//! their business types.
//!
//! # Contract tier
//! Tier 1, frozen inter-node wire contract (owner directives ef978715 and e3280055). The websocket handshake, the connect exchange,
//! the message layout, the op and flag numbers, the handler ids, the route paths and the msgp encodings of the payload types are
//! spoken between nodes of one cluster and with the reference build, byte for byte. A change needs a version bump (`apiVersion`, a
//! new handler id) and a mixed-cluster test. The tests that pin them (`tests/grid_wire.rs`, `tests/grid_transport.rs`,
//! `tests/contract.rs`, and the root's `tests/grid_captured.rs` with payloads captured from a live the reference node pair) must
//! stay green and are never weakened.
//!
//! # Public contract
//! Everything is exported from [`internal::grid`] (the module tree of the package; the application crate `s3lite-services` keeps
//! the path alive with `pub use s3lite_grid::internal::grid;`). Names keep the spelling; fallible functions return
//! `anyhow::Result`.
//!
//! ## Connection and frames
//! * Routes: `RoutePath = "/<vendor>/grid/v1"` (storage, peer and bootstrap calls) and `RouteLockPath = "/<vendor>/grid/lock/v1"`
//!   (the dedicated lock grid). A `Manager` serves its route with `Manager::Handler`. A request the validator refuses is answered
//!   403, a request that is not a valid websocket upgrade is answered 400, 405 or 426 (with `Sec-WebSocket-Version: 13`), any other
//!   path is the router's 404.
//! * Direction: for every pair of hosts exactly one side dials. `shouldConnect(local, remote)` compares
//!   `xxh3_64(local ++ remote)` with `xxh3_64(remote ++ local)` (ties broken by host name), so both sides agree
//!   without talking.
//! * Handshake: RFC 6455 (`Sec-WebSocket-Accept` derived from the client key); then the client sends a `connectReq` (msgp map: `ID`
//!   bin16, `Host`, `Time` ext 5 = `time.Time`, `Token`) inside an `OpConnect` message and the server answers `connectResp {ID,
//!   Accepted, RejectedReason}`. Rejections carry their reason as text: `unknown incoming host: <host>` (host not in the configured
//!   set), `time difference too large between servers` (clock skew over 5 minutes), `auth token: <err>` (the `AuthToken` callback
//!   refused the token), `error parsing connectReq: ..`, `unexpected connect op: ..`.
//! * Frames: every grid message is one FIN binary websocket frame (client frames are masked, server frames are not;
//!   header up to `MaxHeaderSize` = 14 bytes). Several queued messages are merged into one `OpMerged` message (at
//!   most `maxMergeMessages` = 50 messages, below the 32 KiB write buffer).
//! * Message: a msgp array of 7 (`msgp:tuple`): `MuxID` u64, `Seq` u32, `DeadlineMS` u32, `Handler` u8, `Op` u8,
//!   `Flags` u8, `Payload` bin (nil, or empty with `FlagPayloadIsZero`). Optional trailers follow the msgp value, in
//!   this order: the 32 byte sub-route id (`FlagSubroute`, derived from the handler id and the sub-route text), then
//!   the CRC (`FlagCRCxxh3`, the low 32 bits of `xxh3_64` over everything before it, little endian). A bad CRC, a
//!   short trailer, a wrong array length or a payload of the wrong type is an `Err`, never a panic.
//! * Ops 1..=17: `OpConnect`, `OpConnectResponse`, `OpPing`, `OpPong`, `OpConnectMux`, `OpMuxConnectError`,
//!   `OpDisconnectClientMux`, `OpDisconnectServerMux`, `OpMuxClientMsg`, `OpMuxServerMsg`, `OpUnblockSrvMux`,
//!   `OpUnblockClMux`, `OpAckMux`, `OpRequest`, `OpResponse`, `OpDisconnect`, `OpMerged`. Flags: `FlagCRCxxh3` 1,
//!   `FlagEOF` 2, `FlagStateless` 4, `FlagPayloadIsErr` 8, `FlagPayloadIsZero` 16, `FlagSubroute` 32. A response with
//!   `FlagPayloadIsErr` carries the error text of the remote handler (`RemoteErr`).
//!
//! ## Mux (calls over the one connection)
//! * A call is a mux: the caller picks sequential `MuxID`s (released when the call ends). A single request is one
//!   stateless `OpRequest` answered by one `OpResponse`; a stream is `OpConnectMux`, then `OpMuxClientMsg` /
//!   `OpMuxServerMsg` messages whose `Seq` must be consecutive (a gap is a disconnect of that mux), flow control with
//!   `OpUnblockSrvMux` / `OpUnblockClMux` / `OpAckMux`, and the end of a side is `FlagEOF` or a disconnect op. A
//!   stream handler gets `InCapacity` / `OutCapacity` bounded channels, so a slow reader blocks its own mux only.
//! * Cancelling the caller's context sends `OpDisconnectServerMux`, which cancels the handler context on the
//!   server; a lost connection fails every open call with `ErrDisconnected` ("remote disconnected") and the
//!   connection is dialled again after a randomised pause (about one to two `defaultDialTimeout`).
//!
//! ## Timeouts
//! `clientPingInterval` 15 s (a mux client pings an idle stream; the server cancels a mux whose client was silent for
//! more than four intervals), `connPingInterval` 10 s (connection level ping; a connection without a fresh pong is
//! closed and dialled again), `connWriteTimeout` 3 s, `defaultDialTimeout` 2 s, `MaxDeadline` (`DeadlineMS` is a u32
//! of milliseconds). A single request whose context has no deadline gets `defaultSingleRequestTimeout` 60 s
//! (`ManagerOptions::SingleRequestTimeout`); a handler answer that arrives after the caller's deadline is dropped.
//!
//! ## Handler registration (the inversion point)
//! Handler ids are the frozen numbers `HandlerLockLock = 1` .. `HandlerRestoreCapability = 78` (`HandlerID::String`
//! gives the stringer names, asserted at compile time in `handlers_string.rs`); `handlerTest`, `handlerTest2` and
//! `handlerLast` are reserved. The transport does not know what a handler does: the service that owns a call
//! registers it on the `Manager` of its grid.
//! * raw: `Manager::RegisterSingleHandler(id, SingleHandlerFn, subroutes)` and `RegisterStreamingHandler(id,
//!   StreamHandler)`. Registering an id twice is `ErrHandlerAlreadyExists`, calling an unregistered one answers
//!   `ErrUnknownHandler` ("unknown mux handler").
//! * typed: `NewSingleHandler::<Req, Resp>(id, new_req, new_resp)` (+ `AllowCallRequestPool`, `IgnoreNilConn`,
//!   `WithSharedResponse`), then `.Register(&manager, handle, subroute)` on the server and `.Call(ctx, requester,
//!   req)` on the client; streams with `newStreamHandler::<Payload, Req, Resp>(id)`. `Req` and `Resp` implement
//!   `RoundTripper` (msgp `MarshalMsg` / `UnmarshalMsg` / `Msgsize`, optional recycling).
//! * payload codecs: the grid owns the trait and three exported macros (`impl_RoundTripper_msgp!` for types that carry the
//!   reference msgp codec as inherent methods, `impl_RoundTripper_inherent!` when the type also recycles,
//!   `impl_RoundTripper_serde!` for types not yet ported to msgp). The crate registers the payloads of the crates below it
//!   (`s3lite-types`, `s3lite-rpc-proto`, `s3lite-dsync`) and the generic containers `Bytes`, `MSS`, `Array<T>`, `JSON<T>`,
//!   `URLValues`, `NoPayload`. A payload type that lives in a crate above the grid registers itself with these macros next to its
//!   handler (the orphan rule allows `impl RoundTripper for <local type>`).
//!
//! ## Panic isolation
//! A panicking handler never takes the connection or the process down. A single handler runs under `catch_unwind`:
//! the caller receives `RemoteErr` "handleMessages: panic recovered: <message>" and the connection keeps serving; a
//! stream handler future is caught the same way and the stream ends with "handler panic: <message>". The read and
//! write loops of a connection and the HTTP upgrade handler are caught too: a loop panic is logged
//! (`logger::LogIf`, subsystem `grid`) and the connection is closed and dialled again, the upgrade answers 500.
//! `panicText` formats a payload (`&str`, `String`, anything else). `AuthToken` runs inside the guarded upgrade
//! handler; the `Incoming` / `Outgoing` byte counters of `ManagerOptions` run on the connection tasks and must not
//! panic. The transport uses `parking_lot` locks, which are not poisoned by a panic.
//!
//! ## Back edges that were cut
//! The grid reads no root global: deployment id, node name, TLS roots, tokens and dialers reach it through `ManagerOptions` /
//! `ConnectWS`, down to the deadline of a single request that carries none (`ManagerOptions::SingleRequestTimeout`, 60 s by
//! default). The function variables `GetByteBuffer` / `PutByteBuffer` are plain operations on the buffer pools. Back edges into
//! `cmd` of the monolith and how each was resolved: the 23 payload types of `s3lite-types` and `s3lite-rpc-proto` are named by
//! their crate paths (the grid ranks above both); `BucketOptions` moved from `s3lite-ports` into `s3lite-types` (pure data: three
//! bools and its msgp codec); `lockRequesterInfo`, `ServerSystemConfig`, `MetricV2`, `SRMetricsSummary`, `DailyAllTierStats` and
//! `realtimeMetrics` stay in the root crate and are registered there with the exported macros (inversion, `cmd::grid`);
//! `listPathOptions` and the listing cache state `metacache` live in `s3lite-metacache` (R6, left of the grid) and are registered
//! here; `LockArgs` / `LockResp` (dsync), `BucketBandwidthReport` (kernel) and the admin_types DTOs are lower crates and named
//! directly.
//!
//! # Seams
//! The moved files keep their `crate::vendor`, `crate::admin_types`, `crate::pkg::net` and `crate::internal::{logger,
//! pubsub, bpool, ioutil, hash, http, dsync, bucket}` paths; the private re-exports at the end of this
//! file and in `internal` resolve them to the lower crates.
#![warn(unused_must_use)]

pub mod internal;
pub mod prelude;

#[doc(hidden)]
pub mod __private {
    //! Names the exported payload macros expand to (callers need not have a matching `Result` in scope).
    pub use anyhow::Result;
}

// Layered seam (technique E1): the moved files keep their `crate::vendor::..`, `crate::admin_types`, `crate::pkg::..`,
// `crate::domain::..` paths.
pub(crate) use s3lite_admin_types as admin_types;
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::net;
}

#[cfg(test)]
mod channel_writer_tests;

#[cfg(test)]
mod codec_gaps_tests;

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod corrupt_length_tests;

#[cfg(test)]
mod env_default_tests;

#[cfg(test)]
mod grid_transport_tests;

#[cfg(test)]
mod grid_wire_tests;

#[cfg(test)]
mod handlers_tests;

#[cfg(test)]
mod message_codec_tests;

#[cfg(test)]
mod panic_isolation_tests;

#[cfg(test)]
mod panics_tests;

#[cfg(test)]
mod payload_types_tests;

#[cfg(test)]
mod request_timeout_tests;

#[cfg(test)]
mod sync_handler_load_tests;

#[cfg(test)]
mod transport_tests;

#[cfg(test)]
mod websocket_tests;

#[cfg(test)]
mod wire_texts_tests;

#[cfg(test)]
mod handshake_write_tests;
#[cfg(test)]
mod vendor_idents_tests;
