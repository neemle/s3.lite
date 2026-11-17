//! s3lite-notify (rank R4): the bucket-notification delivery side. It depends on `s3lite-bucket-rules` (the event
//! vocabulary: `Event`, `Name`, `TargetID`, `TargetIDSet`, `TargetLookup`), `s3lite-logger` (the retrying queue store and
//! the log-once sink), `s3lite-http` (TLS client configuration, certificate manager), `s3lite-config` (the key/value
//! configuration model), `s3lite-kernel` and `s3lite-gostd`.
//!
//! The tree mirrors the monolith (`internal::event::{target, targetlist}`, `internal::config::{notify, lambda}`), and
//! the application crate `s3lite-services` keeps every old path alive with glob re-exports (`pub use s3lite_notify::internal::event::*;`,
//! `pub use s3lite_notify::internal::config::{lambda, notify};`).
//!
//! # Public contract
//!
//! ## Targets (`internal::event::target`)
//! Ten kinds: `webhook`, `amqp`, `elasticsearch`, `kafka`, `mqtt`, `mysql`, `nats`, `nsq`, `postgresql`, `redis`. Each has
//! an `*Args` type (serde names as in the stored config.json, `Validate()` with fixed error texts), its key and
//! environment-variable constants (`S3LITE_NOTIFY_<KIND>_<KEY>[_<TARGET>]`) and a `New*Target(id, args, logOnce)` constructor
//! returning a target whose `ID()` is `<id>:<kind>`.
//! * `Save(event)`: with a queue directory the event is only stored (`<queue_dir>/<prefix>-<kind>-<id>`, one `.event`
//!   file per event) and replayed in the background every 3 s until it is delivered; without one it is sent at once and a
//!   network failure is reported as `store::ErrNotConnected`.
//! * `SendFromStore(key)`: sends the stored event and deletes it on success; a key that no longer exists is not an
//!   error (the replay may have been faster).
//! * `webhook`: POSTs `{"EventName", "Key": "<bucket>/<unescaped object>", "Records": [event]}` as `application/json`.
//!   `Authorization` is `Bearer <token>` for a one-word token, the token as is for a two-word one (`Basic ...`), and
//!   absent otherwise. 2xx is success; 403 and every other status are errors with a hint on the endpoint / token. The
//!   dial address gets `:80` / `:443` when the endpoint has no port; other schemes are rejected at construction.
//!
//! ## Target list (`internal::event::{EventTarget, TargetStore, TargetList, NewTargetList}`)
//! `Add` (duplicate IDs are rejected; targets before the duplicate stay), `Exists` (also the bucket-rules `TargetLookup`),
//! `Remove` (closes, then forgets), `List`, `Targets`, `TargetMap`, `Send(event, ids, sync)` and `Stats()`.
//! A synchronous send saves to every selected target on its own thread and returns when all are done; a failure is
//! counted (`EventsErrorsTotal`, per-target `FailedEvents`) and logged once per target, never returned. An asynchronous send
//! queues (capacity 50000; a full queue counts a skipped event) for the workers started by `startSendWorkers(n)`, which
//! stop with the list's context. `Stats().TargetStats[id].CurrentQueue` is the length of the target's queue store.
//!
//! ## Configuration (`internal::config::notify`, `internal::config::lambda`)
//! `DefaultNotificationKVS` (ten sub-systems, all off by default), `GetNotify<Kind>` (environment over stored value over
//! default; a disabled target is skipped; values are validated), `checkValidNotificationKeysForSubSys` (unknown keys are
//! rejected for enabled targets only), `fetchSubSysTargets` / `FetchEnabledTargets` (build the targets; one broken
//! sub-system fails the whole fetch, kept deliberately), `TestSubSysNotificationTargets`.
//!
//! # Cargo features
//! `amqp`, `mqtt`, `nats`, `mysql`, `postgres`, `redis` (each pulls its broker client crate), `kafka`, `elasticsearch`,
//! `nsq` (client code only); all are on by default. Args, constants, defaults, help and `Validate` are compiled in every
//! build, so a stored configuration of any kind can be read and edited. With a feature off, enabling a target of that kind
//! is a configuration error raised when the targets are built (`targetKindDisabled`), and `Validate` falls back to the
//! checks that need no client (`amqp`: an `amqp(s)://` URL with a host; `mysql`: a DSN with a database slash).
//!
//! # Global state
//! None of its own. The environment (`kernel::pkg::env`) and the logger registry are process-wide, and the shutdown context
//! is the kernel's `GlobalContext` (used to log send failures). Locks are `parking_lot` locks (no poisoning).
//!
//! # Panic behaviour (pinned by `tests/it/panics.rs`)
//! A target that panics in `Save` during a synchronous send panics the caller of `Send` after the other targets were
//! served (scoped threads join first) and releases the in-flight counters. A target that panics in `Close` panics `Remove`
//! and stays registered. An asynchronous send never runs a target on the caller's thread.
//!
//! # Cut edges
//! `crate::cmd::GlobalContext` (the kernel's `global_context::GlobalContext` now) and `crate::ports::events::{EventTarget,
//! TargetStore}` (defined in `targetlist`, re-exported by the root's `ports::events`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod internal;
pub mod pkg;
mod prelude;
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
