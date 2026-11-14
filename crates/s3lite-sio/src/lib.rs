//! s3lite-sio: the DARE 1.0 / 2.0 stream encryption format of minio/sio (plus the small subset of
//! secure-io/sio-go, `Algorithm` / `Stream`, used for KMS-managed config encryption). Rank R0: the crate
//! depends on no other s3lite crate.
//!
//! The bytes this crate writes are an **on-disk and on-wire format (contract tier 1)**: they must stay
//! bit-identical to the Go implementation. They are pinned by the golden vectors in `src/tests.rs`.
//!
//! # DARE 2.0 package layout (all integers little endian)
//!
//! ```text
//!  header (16 bytes)                                         payload      tag
//!  +---------+----------+-------------+--------+----------+-----------+---------+
//!  | version | cipher   | payload-1   | seqnum | rand     | ciphertext| 16 byte |
//!  | 1 byte  | 1 byte   | 2 bytes     | 4 byte | 8 bytes  | 1..=64KiB | AEAD tag|
//!  +---------+----------+-------------+--------+----------+-----------+---------+
//! ```
//! * AEAD nonce = header[4..16] (sequence number || random), additional data = header[0..4].
//! * The most significant bit of the cipher byte marks the final package (DARE 2.0 only).
//! * An empty plaintext produces an empty ciphertext.
//!
//! # Public contract
//!
//! Everything below is re-exported at the crate root; the Go-style names are frozen because ported code
//! (and the golden tests) call them.
//!
//! | Area | Items |
//! |---|---|
//! | Format constants | [`Version10`], [`Version20`], [`AES_GCM`], [`CHACHA20_POLY1305`], [`CipherSuite`] |
//! | Configuration | [`Config`] (key, version range, cipher suites, first sequence number, optional nonce) |
//! | Errors | [`SioError`] and the `Err*` / [`NotAuthentic`] constants. Every function returns `anyhow::Result`. Configuration and size errors have the [`SioError`] as the root cause (`err.downcast_ref::<SioError>()`); errors found while streaming are `std::io::Error`s that wrap it (`ErrorKind::InvalidData`, `UnexpectedEof` for [`ErrUnexpectedEOF`]; `io_err.get_ref()` yields the [`SioError`]), IO failures of the wrapped reader/writer pass through unchanged |
//! | Sizes | [`EncryptedSize`], [`DecryptedSize`] (exact ciphertext/plaintext length conversion, `Err*TooLarge` / [`ErrPayloadTooShort`]) |
//! | One shot | [`Encrypt`], [`Decrypt`] (reader to writer), [`EncryptBuffer`], [`DecryptBuffer`] (slice to `Vec`, destination via [`DstBuffer`]) |
//! | Adapters | [`EncryptReader`], [`DecryptReader`], [`EncryptWriter`], [`DecryptWriter`]: sync `Read`/`Write` always, tokio `AsyncRead`/`AsyncWrite` when the wrapped value is async. The output type is chosen by the caller through [`FromDare`] (the concrete [`DareReader`] / [`DareWriter`] or `Box<dyn Read + Send>`, `Box<dyn AsyncRead + Send + Unpin>`, ...). A writer must be finished with [`DareWriter::Close`] (sync) or `shutdown().await` (async): decryption verifies completeness there |
//! | sio-go STREAM | [`Algorithm`] ([`AES_256_GCM`], [`ChaCha20Poly1305`]; serde as its name), [`Algorithm::Stream`] -> [`Stream`] -> [`StreamReader`] (16 KiB fragments, [`DefaultBufSize`]) |
//! | Hardware probe | [`sioutil::NativeAES`] (decides the default cipher suite order) |
//!
//! Semantics worth knowing: decryption is strict. A package with a wrong version, cipher, sequence number,
//! nonce or tag, trailing data after the final DARE 2.0 package, and a DARE 2.0 stream without a final
//! package (truncation) are all errors; no plaintext of the failing package is released. An empty ciphertext
//! decrypts to an empty plaintext.
//!
//! Internals (`AEAD`, `EncCore`, `DecCore`, `Core`) are `pub(crate)` and not part of the contract.
// The Go-derived public names (`Version20`, `EncryptReader`, `AES_256_GCM`, ...) are the contract.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![warn(unused_must_use)]

mod adapters;
mod api;
mod format;
mod prelude;

pub use adapters::*;
pub use api::*;
pub use format::*;

#[cfg(test)]
mod tests;
