//! s3lite-crypto (rank R4): server-side encryption key sealing (SSE-S3, SSE-KMS, SSE-C), the KMS abstraction and its
//! implementations (KES client, static single key, stub), and the KMS configuration read from the environment.
//! It depends on `s3lite-gostd`, `s3lite-kernel`, `s3lite-sio` (DARE), `s3lite-config` (`ParseBool`,
//! `DecryptLegacyPEM`), `s3lite-madmin` (KMS status DTOs), `s3lite-logger` and `s3lite-http` (header names,
//! `pkg::certs`). It knows nothing about the object layer, IAM or `cmd`; `cmd::encryption_v1` (the object-level
//! seal/unseal driver that needs `ObjectInfo`) stays in the root crate until W5.
//!
//! # Public contract
//! The tree mirrors the monolith, so the application crate `s3lite-services` keeps every old path alive with one-line re-exports
//! (`pub use s3lite_crypto::internal::{crypto, kms}; pub use s3lite_crypto::kms_go;`). Names keep the spelling of the
//! ported Go packages.
//!
//! ## `internal::crypto` (Go `internal/crypto`)
//! * **Key sealing**: [`GenerateKey`](internal::crypto::GenerateKey) (an `ObjectKey` = HMAC-SHA256 of the external key
//!   over a label and 32 random bytes), `GenerateIV`, `ObjectKey::{Seal, Unseal, DerivePartKey, SealETag,
//!   UnsealETag}`. `Seal` binds the key to the external key, an IV, the domain (`"SSE-C"`, `"SSE-S3"`, `"SSE-KMS"`) and
//!   the canonical `bucket/object` path (Go `path.Join` semantics, `path_Join`/`path_Clean`); the sealed form is the
//!   64 byte DARE 2.0 package of [`SealedKey`](internal::crypto::SealedKey). Algorithm names: `SealAlgorithm`
//!   (`DAREv2-HMAC-SHA256`) for new objects, `InsecureSealAlgorithm` (`DARE-SHA256`, DARE 1.0, unseal only).
//! * **SSE types**: the singletons `S3`, `S3KMS`, `SSEC`, `SSECopy` implement `Type` (`String`, `IsRequested`,
//!   `IsEncrypted`) and own the header parsing (`ParseHTTP`) and the metadata mapping (`CreateMetadata`,
//!   `ParseMetadata`, `UnsealObjectKey`). `IsRequested`/`Requested` classify request headers, `IsEncrypted` stored
//!   metadata, `RemoveSensitiveEntries`/`RemoveSSEHeaders`/`RemoveInternalEntries`/`RemoveSensitiveHeaders` clean
//!   them, `CreateMultipartMetadata`/`IsMultiPart` mark multipart objects.
//! * **Streams**: `EncryptSinglePart`, `EncryptMultiPart` (per part key `DerivePartKey(part)`), `DecryptSinglePart`
//!   (range: skips `offset % 64 KiB` plaintext bytes and stops after `length`).
//! * Knobs: `LookupAutoEncryption` (`MINIO_KMS_AUTO_ENCRYPTION`, default off), `DARECiphers`; `TLSCiphers` and
//!   `TLSCiphersBackwardCompatible` are re-exports of `s3lite_gostd::vendor::crypto_tls` (they moved down so that etcd,
//!   idp and the HTTP transports do not need this crate).
//!
//! ## `internal::kms` (Go `internal/kms`)
//! * [`KMS`](internal::kms::KMS) wraps one connection (`conn`, also exported as the public trait
//!   [`Kms`](internal::kms::Kms)) and adds the default key, request metrics (`Metrics`: ok / defined error /
//!   failure counters and a cumulative latency histogram) and the `Name == ""` -> default key rule. Requests:
//!   `GenerateKey` (a data key bound to an associated [`Context`](internal::kms::Context)), `Decrypt`, `MAC`,
//!   `CreateKey`, `ListKeys`, `Status`, `Version`, `APIs`. Errors are [`kms::Error`](internal::kms::Error) values
//!   (`ErrKeyNotFound`, `ErrKeyExists`, `ErrDecrypt`, `ErrPermission`, `ErrNotSupported`); an error with code >= 500
//!   counts as a failure, everything else as a defined error.
//! * Implementations: `NewBuiltin` / `ParseSecretKey` (static key, `<name>:<base64 32 bytes>`), the KES client
//!   (`kesConn` over `kms_go::kes`), the MinKMS connection and `NewStub` (tests; fixed data key, echoing `Decrypt`).
//!   A downstream crate may implement `Kms` and build a `KMS` around it.
//! * `Context::MarshalText` is the canonical JSON of the associated data (sorted keys, Go HTML-safe escaping); the
//!   bytes are authenticated by the KMS, so they are an on-disk contract. `DEK` has a text form (`keyid`, optional
//!   `version`, base64 `ciphertext`).
//! * **Configuration** (`IsPresent`, `Connect(ctx, ConnectionOptions)`): exactly one of the KMS families may be set,
//!   otherwise `IsPresent` returns an error naming the conflict or the missing variable:
//!   MinKMS `MINIO_KMS_SERVER`, `MINIO_KMS_ENCLAVE`, `MINIO_KMS_SSE_KEY`, `MINIO_KMS_API_KEY`;
//!   KES `MINIO_KMS_KES_ENDPOINT`, `MINIO_KMS_KES_KEY_NAME`, then either `MINIO_KMS_KES_API_KEY` or
//!   `MINIO_KMS_KES_CERT_FILE` + `MINIO_KMS_KES_KEY_FILE` (+ `MINIO_KMS_KES_KEY_PASSWORD`), optional
//!   `MINIO_KMS_KES_CAPATH`; static key `MINIO_KMS_SECRET_KEY` or `MINIO_KMS_SECRET_KEY_FILE` (an empty value or a
//!   missing file counts as unset: the docker image always sets the file variable). `MINIO_KMS_REPLICATE_KEYID=off`
//!   disables replicating key IDs (`ReplicateKeyID`, read once). `Connect` spawns a keep-alive task for KES that
//!   stops when the passed token is cancelled, and watches a KES client certificate file (SIGHUP / 15 min).
//!
//! ## `kms_go` (Go `kms-go`)
//! `kes`: the KES REST client (`NewClient`, `ParseAPIKey`, `GenerateCertificate` for API keys, `Version`, `Status`,
//! `CreateKey`, `ListKeys`, `GenerateKey`, `Decrypt`, ...; errors are `kes::Error` with the Go messages). `kms`: the
//! MinKMS shim types; its client is **not implemented**: `Connect` accepts the MinKMS configuration but every
//! request on that connection returns an error.
//!
//! # What the root must install
//! Nothing. The crate has no hooks. Fatal conditions are reported through `logger::CriticalIf` with
//! `s3lite_kernel::domain::kernel::global_context::GlobalContext` (the server shutdown context); the sinks are the
//! ones the logger crate has registered. `internal::config::crypto` (`EncryptBytes` / `DecryptBytes`, IAM and config
//! encryption with a `KMS`) is application glue and uses this crate through the re-export of `s3lite-services`.
//!
//! # Panics
//! The crate spawns one task (the KES keep-alive) and catches no panics. Documented panics, all raised by
//! `logger::CriticalIf` with the `ErrCritical` payload after logging: an external key that is not 32 bytes
//! (`GenerateKey`, `Seal`), a randomness source that cannot deliver 32 bytes (`GenerateKey`, `GenerateIV`), a failed
//! DARE operation on a fresh key, and `CreateMetadata` with a seal algorithm other than `SealAlgorithm` (SSE-C accepts
//! it only on read) or with exactly one of key ID / sealed data key. A panic in a `Kms` implementation unwinds through
//! the `KMS` wrapper to the caller; the wrapper holds no lock across the call, so it stays usable.
//!
//! # On-disk formats (bit compatible with the Go server)
//! Metadata keys (`MetaIV`, `MetaAlgorithm`, `MetaSealedKey*`, `MetaKeyID`, `MetaDataEncryptionKey`, `MetaContext`,
//! `MetaMultipart`), the sealed key layout, the sealed ETag (`SSE-etag` HMAC key over DARE), the builtin KMS data key
//! ciphertext (AES-256-GCM or ChaCha20-Poly1305 with an HMAC/HChaCha20 derived key, IV and nonce appended; legacy JSON
//! ciphertexts are still read) and the canonical context JSON.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
pub(crate) use s3lite_sio as sio;
pub(crate) mod pkg {
    pub use s3lite_http::pkg::certs;
    pub use s3lite_kernel::domain::kernel::{ellipses, wildcard};
    pub use s3lite_kernel::pkg::env;
}
mod prelude;

pub mod internal;
pub mod kms_go;
