//! s3lite-bucket-rules (rank R4): the bucket configuration rule engines (lifecycle, replication, versioning,
//! object lock, CORS, default encryption) and the rules half of the event vocabulary (names, ARNs, target IDs, rules,
//! rules maps and the bucket notification configuration). It knows nothing about the object layer, IAM or `cmd`; the
//! callers pass plain values (`ObjectOpts`, `now`, header maps) and get decisions back.
//! It depends on `s3lite-gostd`, `s3lite-kernel` (time, wildcard, `amztime`, `GlobalContext`), `s3lite-madmin` (the
//! trace type carried by `event::Event`), `s3lite-s3client` (tag parsing), `s3lite-http` (header names),
//! `s3lite-logger` and `s3lite-crypto` (`Requested`, `ARNPrefix` for the default-encryption headers).
//!
//! # Public contract
//! The tree mirrors the monolith, so the application crate `s3lite-services` keeps every old path alive with one-line re-exports
//! (`pub use s3lite_bucket_rules::domain::bucket_rules;`, `pub use s3lite_bucket_rules::internal::bucket::{..};`,
//! `pub use s3lite_bucket_rules::internal::event::*;`). Names keep the spelling of the ported Go packages. Documents
//! follow the AWS S3 XML formats; the XML written by `Serialize` / `MarshalXML` is what the bucket metadata files on
//! disk contain, so element names and order are an on-disk contract.
//!
//! ## `internal::bucket::lifecycle` (Go `internal/bucket/lifecycle`)
//! * **Parsing**: [`ParseLifecycleConfig`](internal::bucket::lifecycle::ParseLifecycleConfig) reads a
//!   `LifecycleConfiguration` (or `BucketLifecycleConfiguration`) document; `ParseLifecycleConfigWithID` also gives
//!   rules without an `ID` a generated one; the retired `AccessTierQuota` element is skipped. `MarshalXMLBytes` /
//!   `UnmarshalXMLBytes` write and read the stored form.
//! * **Validation**: `Lifecycle::Validate(&lock::Retention)`: 1..=1000 rules, unique IDs, `Status` is `Enabled` or
//!   `Disabled`, positive `Days`, `Date` at midnight UTC, exactly one expiration kind, transitions need a storage
//!   class, and a bucket with object lock rejects `ExpiredObjectAllVersions` and `DelMarkerExpiration`.
//! * **Evaluation**: `Lifecycle::Eval(&ObjectOpts)` (now) and `eval(&ObjectOpts, now, remaining_noncurrent)` (explicit
//!   instant; a zero `now` returns the upcoming event) return one [`Event`](internal::bucket::lifecycle::Event):
//!   the action (`DeleteAction`, `DeleteVersionAction`, `DeleteAllVersionsAction`, `DelMarkerDeleteAllVersionsAction`,
//!   `TransitionAction`, `TransitionVersionAction`, `DeleteRestoredAction`, `DeleteRestoredVersionAction`,
//!   `NoneAction`), the rule ID, the due time and the storage class. Rules are filtered by status, prefix, tags and
//!   object size. Expiry and transition times are `ModTime + Days` rounded up to the next UTC midnight
//!   (`ExpectedExpiryTime`); a rule fires strictly after its due time. Noncurrent versions count from the
//!   successor's `ModTime` and honour `NewerNoncurrentVersions`. A delete marker that is the only version is removed
//!   by `ExpiredObjectDeleteMarker` or by `Expiration.Days`; `DelMarkerExpiration` removes a latest marker with all
//!   versions. When several events are due, expiration wins over transition, otherwise the earlier due time.
//! * `Evaluator` (`NewEvaluator(lc).WithLockRetention(..).WithReplicationConfig(..)`) evaluates all versions of one
//!   object at once (`Eval` requires `ObjectOpts::NumVersions` to equal the number of versions passed): it feeds each
//!   noncurrent version the count of newer spared versions, cancels version deletes of locked versions
//!   (`IsObjectLocked`: legal hold, or retention until a future date; an unreadable clock counts as locked) and of
//!   versions pending replication, and refuses delete-all actions on a bucket with object lock.
//!   `SetPredictionHeaders` writes `x-amz-expiration` / the transition header for GET and HEAD responses.
//!
//! ## `domain::bucket_rules::replication`, `versioning`, `cors`
//! * `replication::ParseConfig` reads `ReplicationConfiguration` (default `ReplicaModifications` = Enabled, default
//!   `DeleteReplication` = Disabled); `Config::Validate(bucket, same_target)` checks the rule count (1..=1000),
//!   unique priorities, filters, destination ARNs (`arn:minio:replication:` targets or the legacy `arn:aws:s3:::` form
//!   that needs `Role`) and the delete-marker / existing-object settings. `FilterActionableRules`, `Replicate`,
//!   `FilterTargetArns`, `HasActiveRules`, `HasExistingObjectReplication` select rules for an `ObjectOpts`.
//! * `versioning::ParseConfig` reads `VersioningConfiguration` (`Enabled` / `Suspended` only, at most 10
//!   `ExcludedPrefixes` and only while enabled, `ExcludeFolders`); `PrefixEnabled`, `PrefixSuspended` and `Versioned`
//!   answer per object name.
//! * `cors::ParseBucketCorsConfig` reads `CORSConfiguration` strictly (unknown elements are errors), `Config::Validate`
//!   applies the S3 limits (1..=100 rules, origin/header patterns with at most one `*`, methods
//!   GET/PUT/HEAD/POST/DELETE, `MaxAgeSeconds` 0..=2^31-1), `MatchRule` / `MatchPreflight` pick the first rule whose
//!   origin, method and requested headers are allowed.
//!
//! ## `internal::bucket::object::lock` and `internal::bucket::encryption`
//! * `lock::ParseObjectLockConfig` (bucket, `ObjectLockEnabled` must be `Enabled`, default retention in `Days` up to
//!   36500 or `Years` up to 100), `ParseObjectRetention`, `ParseObjectLegalHold`, and the request header parsers
//!   `ParseObjectLockRetentionHeaders` / `ParseObjectLockLegalHoldHeaders`. Retention dates are compared with
//!   `UTCNowNTP()`: the local clock, or the NTP server named by `S3LITE_NTP_SERVER`; when the clock cannot be read the
//!   check logs through `s3lite-logger` and fails closed (the object stays retained).
//! * `encryption::ParseBucketSSEConfig` reads `ServerSideEncryptionConfiguration` (exactly one rule, `AES256` without a
//!   key or `aws:kms` with a key); `BucketSSEConfig::Apply` adds the default SSE headers to a request unless it
//!   already asks for encryption.
//!
//! ## `internal::event` (the rules half; the targets and the target list are in the notify layer)
//! * [`Name`](internal::event::Name): the S3 event names with `String` / `ParseName` (`s3:ObjectCreated:Put`, ...),
//!   abbreviations (`ObjectCreatedAll`, ...) that `Expand` to their members, and `Mask` (one bit per single name).
//! * [`ARN`](internal::event::ARN) (`arn:minio:sqs:<region>:<id>:<type>`, `parseARN`) and
//!   [`TargetID`](internal::event::TargetID) (`<id>:<name>`, `parseTargetID`), `TargetIDSet`.
//! * `Rules` / `RulesMap` / `NewRulesMap`: patterns from prefix and suffix filters (`NewPattern`) mapped to target
//!   sets, keyed by event name; `Match(event, object)` returns the targets to notify.
//! * `Config` / `Queue` / `ParseConfig(reader, region, &L)` read `NotificationConfiguration`, check filters, events and
//!   duplicates, validate every queue ARN against a [`TargetLookup`](internal::event::TargetLookup), stamp the region
//!   and build the `RulesMap`. `TargetLookup` is the single question the rules ask about targets
//!   (`Exists(&TargetID)`); the notify layer's target list implements it (blanket impls cover `&T` and `Arc<T>`).
//!
//! # What the root must install
//! Nothing. The crate has no hooks and no process-wide state beyond the lazily read `S3LITE_NTP_SERVER`. Lock errors are
//! logged with `s3lite_kernel::domain::kernel::global_context::GlobalContext`.
//!
//! # Panics
//! No documented panics; the crate spawns no tasks and catches none. Every parser takes untrusted input, so malformed
//! documents (truncated, wrong element, invalid UTF-8, hostile entities, deep nesting, failing readers) return an
//! error; `tests/it/panics.rs` runs one hostile corpus through all of them.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) mod pkg {
    pub use s3lite_kernel::domain::kernel::wildcard;
    pub use s3lite_kernel::pkg::env;
}
mod prelude;

pub mod domain;
pub mod internal;
