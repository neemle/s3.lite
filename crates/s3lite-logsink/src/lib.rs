//! s3lite-logsink (rank R4): the log sinks of the server and the configuration that builds them. It depends on
//! `s3lite-logger` (the registry and the `LogSink` port it implements), `s3lite-config` (the key/value configuration
//! model), `s3lite-madmin` (entry shapes), `s3lite-kernel` and `s3lite-gostd`. It does not depend on the HTTP crate:
//! the few facts the webhook sink needs from it (deployment ID, server version) come from the logger's `HttpHooks`,
//! and the four header names it sets are private constants.
//!
//! # Public contract
//!
//! The tree mirrors the monolith, and `internal::logger` of this crate **glob re-exports the whole core** of
//! `s3lite-logger`, so the application crate `s3lite-services` keeps every old path alive with one line
//! (`pub use s3lite_logsink::internal::logger::*;`): `logger::LogIf`, `logger::Config`, `logger::target::http::New`, ...
//!
//! ## Configuration (`internal::logger::{config, help, legacy}`)
//! * `Config { Console, HTTP, AuditWebhook, AuditKafka }` (JSON names `console`, `http`, `audit`, `audit_kafka`),
//!   `NewConfig()` (console on, nothing else) and the three default key/value sets `DefaultLoggerWebhookKVS`,
//!   `DefaultAuditWebhookKVS`, `DefaultAuditKafkaKVS` (defaults: `batch_size=1`, `queue_size=100000`, `max_retry=0`,
//!   `retry_interval=3s`, `http_timeout=5s`, `sasl_mechanism=plain`, everything else empty/off).
//! * `LookupConfigForSubSys(ctx, scfg, subsys)` builds the `Config` of one sub-system (`logger_webhook`,
//!   `audit_webhook`, `audit_kafka`; any other name yields an empty `Config`). Precedence per key: environment
//!   (`S3LITE_LOGGER_WEBHOOK_<KEY>[_<TARGET>]`, `S3LITE_AUDIT_WEBHOOK_...`, `S3LITE_AUDIT_KAFKA_...`) over the stored
//!   key/value set over the default. The legacy `S3LITE_LOGGER_HTTP_ENDPOINT[_<TARGET>]` and
//!   `S3LITE_AUDIT_LOGGER_HTTP_ENDPOINT[_<TARGET>]` variables enable a target and win over a stored one of the same
//!   name; an unparsable legacy endpoint is skipped and reported once through `LogOnceIf`. Validation errors:
//!   `queue_size`/`batch_size` must be positive, `max_retry` not negative, `retry_interval` at most 1 minute,
//!   `http_timeout` at least 1 second, the endpoint an http(s) URL, a client certificate needs its key, unknown keys
//!   are rejected, kafka needs brokers. A target whose `enable` value is off *or unparsable* is skipped silently.
//!   `ValidateSubSysConfig` is the lookup without the result.
//! * `Help`, `HelpWebhook`, `HelpKafka` (the `mc admin config` help tables) and the legacy migration helpers
//!   `SetLoggerHTTP` / `SetLoggerHTTPAudit` (enabled legacy targets become `enable/endpoint/auth_token` key/value sets).
//!
//! ## Sinks (`internal::logger::target`)
//! * `console::New(writer)`: `Send(entry)` prints an error entry as the multi-line API/time/ids/error/tags/numbered
//!   trace block, an `EVENT` entry as its bare message, and every entry as one JSON line in JSON mode. An entry without
//!   a trace (no stack frames could be resolved) is printed with an empty trace. It is not a `LogSink`; the server
//!   registers its own console target.
//! * `http::New(Config)` (`Target`, a `LogSink`): a bounded in-memory queue (or, with `QueueDir`, a persistent queue
//!   store that is replayed) drained by 1..16 worker threads; entries are POSTed as JSON lines, one request per
//!   `BatchSize` entries (`Content-Type: application/json` only for batch size 1), with the headers
//!   `x-minio-webhook-payload-count`, `x-minio-deployment-id`, `x-minio-version`, `User-Agent` and `Authorization`.
//!   2xx is success; failures count in `Stats().FailedMessages`, are retried every `RetryIntvl` (forever when
//!   `MaxRetry` is 0) and mark the target offline. A full queue makes `Send` fail with `log buffer full`. `Cancel`
//!   flushes the workers and closes the queue; later entries are dropped, or handed to the target assigned with
//!   `AssignMigrateTarget`. `CreateOrAdjustGlobalBuffer` sizes the process-wide hand-over buffer of a re-configured
//!   target (queue size + batch size x workers).
//! * `kafka::New(Config)` (`Target`, a `LogSink`): the same queue model towards a Kafka topic (SASL plain/SCRAM,
//!   TLS); `validate`, `Init`, `Send`, `Cancel`, `Stats`; `sasl_mechanism` selects the SCRAM mechanism; the producer is `s3lite-kafka` (rskafka).
//! * `testlogger`: an auto-registering sink that forwards log entries to a test's output (tests only).
//!
//! ## Registry updates (`internal::logger::targets`)
//! `UpdateHTTPWebhooks` / `UpdateAuditWebhooks` (build, migrate, initialize and swap the http targets of the system or
//! audit list, keep the other types, cancel the old ones in the background) and `UpdateAuditKafkaTargets` (the same
//! for kafka; a target whose `Init` fails is still registered and its error is returned). The registry itself
//! (`systemTargets`, `AddSystemTarget`, ...) lives in `s3lite-logger`.
//!
//! # Global state
//! The process-wide hand-over buffers of the http sink (`logChBuffers`, guarded by `logChLock`; lock order: `logChLock`
//! first), and the registry of `s3lite-logger`. Locks are `parking_lot` locks (no poisoning).
//!
//! # Panic behaviour (pinned by `tests/it/panics.rs` and `console_target.rs`)
//! A sink that panics in `Send` surfaces in the logging call and leaves the registry usable (the update functions
//! keep working); each `Cancel` of `cancelTargets` runs on its own thread, so a panicking `Cancel` neither reaches the
//! caller nor stops the other sinks; a console writer that panics while the sink holds its lock does not poison it.
//!
//! # Fixed on the way out of the monolith
//! * The first http target of a name had no global hand-over buffer and its worker `unwrap`ped the missing entry
//!   (the buffer was only created when a target was *re-configured*): the worker died and `Cancel` then waited for it
//!   forever. The worker now selects on a never-written channel, like Go's receive from a nil channel.
//! * A request that was in flight while `Cancel` ran set the closed http target back to `online` when it finished (the
//!   status was stored unconditionally); the target then kept entries instead of handing them to its replacement and
//!   dropped them once its queue was closed. The result of a send no longer overwrites `closed`.
//! * The console sink used a poisoning `std` mutex and rejected entries without a trace, which dropped every error
//!   log on the console in binaries without resolvable stack frames.
//!
//! # Cut edges
//! `xhttp::{ContentType, WebhookEventPayloadCount, SrvVersion, SrvDeploymentID, GlobalSrvVersion, GlobalDeploymentID,
//! DrainBody}` (7 refs into the HTTP crate): header names are private constants of the http sink (the wire values are
//! pinned by `tests/it/http_target.rs`), the version and deployment ID are read through `logger::ServerVersion()` /
//! `logger::DeploymentID()` (hooks installed by the root), `DrainBody` is a four-line local helper.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod internal;
pub mod pkg;
mod prelude;
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
pub(crate) use s3lite_madmin as madmin;
