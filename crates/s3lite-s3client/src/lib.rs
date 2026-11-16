//! s3lite-s3client: the S3 client and request signer used for everything that talks to a remote
//! S3 endpoint (bucket replication targets, tiering, batch jobs, health probes, tests). Rank R1: the
//! crate depends only on `s3lite-gostd` and `s3lite-kernel` (bucket-name validation), and on no other s3lite crate.
//!
//! The client signs and sends its own requests (Signature V4 and V2, streaming `aws-chunked` payload
//! signatures, presigned URLs) on top of `reqwest`; there is no AWS SDK dependency.
//!
//! # Public contract
//!
//! Names are frozen: ported application code calls them as they are spelled here.
//!
//! | Area | Items |
//! |---|---|
//! | Construction | [`New`] / [`NewCore`] build a [`Client`] / [`Core`] from an endpoint (`host[:port]`, optionally with scheme and path prefix) and [`Options`] (credentials, `Secure`, fixed `Region`, [`BucketLookupType`], `MaxRetries`). Without a `Region` the bucket location is looked up once per bucket and cached |
//! | Credentials | [`credentials::Provider`] (`Retrieve` / `IsExpired`) wrapped by [`credentials::Credentials`] (cached, refreshed on expiry or after `Expire()`); static V2 / V4, environment (`NewEnvAWS`, `NewEnvSrv`), `Chain`, and the network providers `NewIAM`, `NewSTSAssumeRole`, `NewSTSWebIdentity`, `NewSTSClientGrants`, `NewLDAPIdentity`. Network providers block the calling thread on a private helper thread, so call `Get` from a multi-threaded runtime or `spawn_blocking` |
//! | Client | [`Client`]: bucket calls (`MakeBucket`, `BucketExists`, `ListBuckets`, versioning, object lock, raw sub-resources, tagging), object calls (`StatObject`, lazy [`Object`] reader from `GetObject`, `PutObject` with [`PutObjectOptions`], `RemoveObject`, `RemoveObjects`, `ListObjects`, tagging, retention, legal hold), `Presign*`, `HealthCheck` and the s3.lite extensions `PutObjectsSnowball` / `PutObjectFanOut` |
//! | Low level | [`Core`] derefs to the client and adds `CopyObject`, `CopyObjectPart`, `ListObjects` (V1) / `ListObjectsV2` pages, single-PUT `PutObject` with caller supplied digests and the multipart primitives (`NewMultipartUpload`, `PutObjectPart`, `ListObjectParts`, `CompleteMultipartUpload`, `AbortMultipartUpload`) |
//! | Signer | [`signer`]: [`signer::SignRequest`], `SignV4`, `PreSignV4`, `StreamingSignV4` + [`signer::StreamingChunker`], `SignV2`, `PreSignV2`; pure functions, golden-tested against the AWS documentation examples |
//! | Helpers | [`s3utils`] (endpoint classification, bucket and object name validation, path encoding), [`set::StringSet`], [`tags`], [`encrypt`] (SSE-S3, SSE-KMS, SSE-C descriptors), [`policy`] and [`replication`] (data models), [`xml`] (the small DOM the client parses responses with) |
//! | Errors | every failure from the server is an [`ErrorResponse`] inside the returned `anyhow::Error` (`ToErrorResponse(&err)` finds it, also behind `context`), argument errors are `ErrorResponse`s with `StatusCode` 400, and [`IsNetworkOrHostDown`] classifies transport errors |
//!
//! # Behaviour worth knowing
//!
//! * The leading `ctx: &C` argument of every call accepts any type and is ignored; cancel by dropping the future.
//! * Buffered requests are retried up to `MaxRetries` (or [`DefaultMaxRetry`]) times with jittered exponential
//!   back-off (200 ms unit, 1 s cap) on throttling codes, 408/429/499/5xx statuses and dropped connections; refused
//!   connections, 4xx answers and cancelled contexts are not retried. A region mismatch error moves the cached bucket
//!   region and retries once for free; `ExpiredToken` expires the credentials.
//! * Streaming uploads are never retried (the reader is consumed). Over plain HTTP with V4 credentials they use the
//!   chunk signature chain (`aws-chunked`); over HTTPS the payload is sent as `UNSIGNED-PAYLOAD`.
//! * Putting an object of unknown size (`-1`) is always a multipart upload; a failed multipart upload is aborted.
//! * `GetObject` is lazy: the first read or `Stat` issues the request; `Seek` / `ReadAt` use range requests.
//! * The TLS knobs of a client are `Options::TLS` ([`TlsOptions`]: extra root CAs, skip verification). Clients for
//!   `https` endpoints need a process level rustls `CryptoProvider` (the server installs aws-lc-rs at startup; rustls
//!   cannot choose one itself when several backends are linked).
//!
//! The crate re-exports nothing from `s3lite-gostd`; the frozen shim types in signatures (`Time`, `Reader`,
//! `Header`) are the `s3lite_gostd::vendor` ones.
// The frozen public names keep their upstream spelling (`PutObject`, `StatObject`, `AK`, ...).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
mod prelude;

pub mod pkg;
mod base;
mod types;
mod client;
mod object;
mod request;
mod transport;
pub mod signer;
mod snowball;
pub mod xml;

pub use pkg::{credentials, encrypt, policy, replication, s3utils, set, tags};

pub use types::*;
pub use client::*;
pub use transport::{IntoClientTransport, TransportHandle};
pub use object::Object;
pub use snowball::SnowballContentResolver;

#[cfg(test)]
mod tests;
