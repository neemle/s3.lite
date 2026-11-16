//! s3lite-logger (rank R3): the logging facade of the server. It depends on `s3lite-gostd`, `s3lite-kernel`,
//! `s3lite-auth` (credentials in the request info) and `s3lite-madmin` (the wire shapes of log and audit entries) and
//! on utility crates. It does not know the HTTP layer, the configuration, hashing or any log sink implementation:
//! sinks (console, http, kafka, test) and their configuration live in `s3lite-logsink`.
//!
//! # Public contract
//!
//! The tree mirrors the monolith (`internal::logger`, `internal::store`), so the application crate `s3lite-services` keeps the old paths alive
//! with `pub use s3lite_logger::internal::logger::*;` and `pub use s3lite_logger::internal::store;`. Item names keep
//! the spelling of the ported Go packages. Everything is process-global (Go package state).
//!
//! ## `internal::logger`
//! * **Logging**: `LogIf` / `LogAlwaysIf` / `LogIfNot` / `Event` / `CriticalIf` / `FatalIf` build a
//!   [`madmin::logger::log::Entry`](s3lite_madmin::logger::log::Entry) from the request info in the context and send it
//!   to every system target. `LogIf` ignores `None`, `context canceled`, `http: Server closed` and `drive not found`;
//!   `LogAlwaysIf` only ignores `None`. `CriticalIf` logs and then panics with the `ErrCritical` payload. A target
//!   that fails to send is reported on the console target (never recursively). `DisableLog` silences every kind.
//!   The API name of an entry is the request's API, else `SYSTEM.<subsystem>`. With `EnableAnonymous` the bucket,
//!   object and remote host are replaced by `HashString` (a keyed 256-bit HighwayHash, hex) and the tag values are
//!   dropped.
//! * **Once**: `LogOnceIf` / `LogOnceConsoleIf` log an (id, error) pair once until the leaf error text changes
//!   (`unwrapErrs`, depth 3, kept as ported: a chain that ends within the depth is keyed by the top error itself).
//!   The seen-set is cleared every hour.
//! * **Registry** (the `LogSink` port, trait `Target` is its alias): `systemTargets`, `auditTargets`, `consoleTgt`,
//!   `SystemTargets()`, `AuditTargets()`, `AddSystemTarget` (initializes once, serializes initialization, the first
//!   `TargetConsole` target becomes the console target), `CurrentStats` (`sys_<type>_<n>` / `audit_<type>_<n>`),
//!   `splitTargets`, `cancelTargets`. The target-type vocabulary is `target::loggertypes`
//!   (`TargetType`, `TargetConsole`, `TargetHTTP`, `TargetKafka`, `TargetStats`).
//! * **Audit**: `AuditLog(ctx, w, r, claims, filterKeys)` sends an `incoming` entry built by
//!   `message::audit::ToEntry` (request path/query/headers, response headers, claims, the response statistics of the
//!   hook, access key and tags of the request info) to every audit target; without a request and writer it sends the
//!   entry stored in the context (`SetAuditEntry` / `GetAuditEntry`). `auditDefer` returns an `AuditGuard` that does the
//!   `AuditLog` call on drop (Go's `defer`). A failing audit target is reported once via `LogOnceIf`.
//! * **Request info**: `ReqInfo` (identity fields, `BucketName`/`ObjectName`/`VersionID`/credentials behind
//!   `ReqField`, tags behind a lock), `NewReqInfo`, `SetReqInfo` / `GetReqInfo` (a context without one yields an empty
//!   value, never `None`), `ReqInfoPtr` (nil-tolerant tag forwards). JSON uses the Go field names.
//! * **Console**: `Info`, `Error`, `Warning`, `Startup`, `Fatal`, `FatalIf` print to `Output` (stderr by default) in
//!   pretty, quiet (`EnableQuiet`) or JSON (`EnableJSON`, implies quiet) form. `Fatal*` calls `ExitFunc(1)` (the
//!   process exit by default); `RegisterError` replaces the fatal message renderer.
//! * **Rotating writer**: `NewDir(Options)` returns a `Writer` that spreads a byte stream over files of at most
//!   `MaximumFileSize` bytes, optionally gzipping the finished files.
//! * **Hooks** (see below): `SetHttpHooks`, `HttpHooks`, `ResponseInfo`, `DeploymentID`, `SourceIP`, `ResponseInfoOf`.
//!
//! ## `internal::store`
//! The retrying persistence layer of the queue-style targets: `Key`, the `Store<I>` and `StoreTarget` traits (owned
//! here; the root `ports::events` re-exports them), `QueueStore` (one file per entry or per compressed multi-item
//! entry, entry limit, oldest-first listing), `Batch` (in-memory batch committed to a store when full, on timeout and on
//! `Close`), `replayItems` / `sendItems` (offer every stored key to a target, retry every 3 s until it is accepted).
//!
//! # Cut edges (hooks the root installs)
//! The logger sits beside the HTTP crate and must not depend on it, but the audit and log entries need three facts
//! from it. `SetHttpHooks` takes plain function pointers; the root installs them once at start-up
//! (`internal::logger::install_hooks`, called from `bootstrap::init_all`):
//! * `DeploymentID` (Go `xhttp.GlobalDeploymentID`), default `""`;
//! * `SourceIP(r)` (Go `handlers.GetSourceIP`, forwarded-for aware), default the request's `RemoteAddr`;
//! * `Response(r)` (the response recorder of the trace context: status, sizes, start time, TTFB), default `None`
//!   (status 0 and unknown output bytes in the audit entry).
//!
//! The two response header names the audit entry reads (`x-amz-request-id`, `ETag`) are private constants here; the
//! HTTP crate owns the full header tables.
//!
//! `LogSink` (Go `logger.Target`) and `store::{Store, StoreTarget}` were defined in the root `ports` module; they are
//! owned by this crate now (the registry and the store implementations need them) and the root re-exports them
//! (`ports::logging::LogSink`, `ports::events::{Store, StoreTarget}`).
//!
//! # Global state
//! `DisableLog`, the quiet/json/anonymous flags, `Output`, `ExitFunc`, `errorFmtFunc`, `trimStrings`, the registry
//! (`systemTargets`, `auditTargets`, `consoleTgt`, `systemTargetInitMu`), `logOnce` (and its cleanup thread, started on
//! first use), the three hooks. All locks are `parking_lot` locks: a panic of a target, hook, writer or callback never
//! poisons them, and no lock is held while a target, hook or exit callback runs (the registry is snapshotted first).
//!
//! # Panic behaviour (pinned by `tests/it/panics.rs`)
//! A panic of a target's `Send` propagates to the logging call (like in Go the caller is not shielded) and the targets
//! after it do not get that entry; the next entry is delivered normally. A panic of `Init` during `AddSystemTarget`
//! releases the init lock and leaves the target unregistered. Panicking hooks, output writers, exit functions and
//! error renderers reach the caller and leave the logger usable.
//!
//! # Known behaviours kept from the ported code
//! `ReqInfo::SetTags` is the one deliberate deviation: Go assigns to a copy of the tag, so an existing key kept its old
//! value; here the stored tag is updated. `logOnce` keys on the top error when the chain is shorter than the depth.
//! `Store::Get` of a file without any value is an error (Go indexes out of range). The rotating writer's `listen` loop
//! ends when the writer is closed (Go keeps rotating on the closed pipe) and `Close` waits for it, so every accepted
//! write is in the file when `Close` returns (Go closes the file under bytes the listener has read but not written).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod internal;
pub mod pkg;
mod prelude;
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
pub(crate) use s3lite_madmin as madmin;
