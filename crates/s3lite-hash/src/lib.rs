//! s3lite-hash (rank R3): content hashing and ETags for object payloads. It depends only on the R0/R1 crates
//! `s3lite-gostd` and `s3lite-kernel` (plus RustCrypto and CRC primitives); it knows nothing about the HTTP
//! server, the logger, IAM or storage. The application crate `s3lite-services` keeps the old paths alive with one-line re-exports in
//! `internal` (`pub use s3lite_hash::internal::{etag, hash};`).
//!
//! # Public contract
//! Downstream crates import `s3lite_hash::internal::{etag, hash, headers}`. Names keep the spelling of the ported
//! Go packages (`internal/etag`, `internal/hash`); fallible functions return `anyhow::Result`, verification
//! failures of the readers travel as typed causes inside the returned `io::Error`.
//!
//! ## `etag` (Go `internal/etag`)
//! * [`internal::etag::ETag`]: raw bytes of an S3 ETag. `String` renders hex plus an optional `-N` suffix;
//!   `IsMultipart`, `IsEncrypted` (32 bytes or more), `Parts`, `Format` (an encrypted ETag renders as its last 16
//!   bytes). `Parse` accepts quoted or bare, plain, multipart and encrypted forms; `Get` (HTTP header) is strict:
//!   exactly 128 bit, part number 1..=10000.
//! * `Multipart` (MD5 over the concatenated part digests, `-N` = number of non-multipart, non-encrypted parts),
//!   `Equal`, `Set` / `Get` / `FromContentMD5` / `ContentMD5Requested` on `net/http` headers, `Decrypt` (SSE ETags:
//!   HMAC derived key, DARE 1.0/2.0 packages with AES-256-GCM or ChaCha20-Poly1305).
//! * [`internal::etag::NewReader`] computes the MD5 of everything read (optionally a forced digest) and verifies an
//!   expected ETag at end of stream (`VerifyError` inside an `InvalidData` io error); [`internal::etag::Wrap`]
//!   adds the `Tagger` view to another reader.
//!
//! ## `hash` (Go `internal/hash`)
//! * [`internal::hash::NewReader`] / `NewReaderWithOpts` wrap a source (`AnyReader`) and compute MD5 and optionally
//!   SHA-256 while reading, enforcing the declared size (a longer stream is an overread error), the expected MD5 /
//!   SHA-256 (`BadDigest`, `SHA256Mismatch`), `SetExpectedMin/Max` (`SizeTooSmall/Large`), a client supplied
//!   `x-amz-checksum-*` value (`ChecksumMismatch`) and an optional server side checksum. A reader wrapped in a
//!   second `NewReader` is merged instead of hashed twice (`SizeMismatch`, conflicting digests are errors).
//! * `Checksum` / `ChecksumType` (CRC32, CRC32C, CRC64-NVMe, SHA-1, SHA-256 plus the multipart / full-object /
//!   trailing flags): header parsing (`GetContentChecksum`), the persisted binary form (`AppendTo`,
//!   `ChecksumFromBytes`, `ReadCheckSums`, `ReadPartCheckSums`) and `AddPart` (merge of part CRCs).
//! * `Checker` verifies a digest over a length-limited `ReadCloser`; `sha256::{New, Sum256}`.
//! * [`internal::headers`]: the header names this crate reads. They are copies of `internal::http` (this crate
//!   must not depend on the HTTP crate); a root test pins both spellings together.
//!
//! # Hooks and global state
//! `hash::SetLogIfHook` installs the sink for internal errors (an unexpected part digest length while encoding);
//! the root installs the logger in `bootstrap::init_all`, without it the message goes to stderr. It is write once.
//! There is no other global state.
//!
//! # Panics
//! The crate spawns no tasks and catches no panics. Documented panics: `ETag::Parts` on a multipart-shaped ETag
//! whose suffix is not a number, `Checksum::Matches` for a type without a hasher, `ReaderPtr` methods on `None`.
//! A source that panics unwinds through the reader to the caller; the reader's state lock is released (no
//! poisoning), so the same reader may be read again. Malformed stored checksum bytes (`ReadCheckSums`,
//! `ReadPartCheckSums`, `ChecksumFromBytes`) are rejected without overflow or allocation driven by the stored count.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
mod prelude;

pub mod internal;
