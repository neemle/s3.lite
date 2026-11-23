use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine;
use hmac::{Hmac, Mac};
use md5::Digest;

pub(super) const CONTENT_MD5: http::HeaderName = http::HeaderName::from_static("content-md5");

// dareDecryptBuffer - sio.DecryptBuffer for DARE 1.0 / 2.0 streams (AES-256-GCM or ChaCha20-Poly1305 packages).
//
// An encrypted ETag is a handful of bytes, so the sio stream decoder is reproduced here on top of the AEAD crates
// instead of reaching into the DARE crate: the types crate (etag) must not depend on it.
//   package = header(16) | ciphertext(payload) | tag(16)
//   header  = version | cipher | payload size - 1 (u16 LE) | 12 bytes: 1.0 = seq (u32 LE) + nonce (8);
//             2.0 = random value, top bit of its first byte marks the final package
//   AEAD nonce = header[4..16] (2.0: with the sequence number XOR-ed into its last four bytes, LE),
//   additional data = header[0..4]  (sio dare.go authEncV10 / authEncV20)
pub(super) const DARE_HEADER_SIZE: usize = 16;

pub(super) const DARE_TAG_SIZE: usize = 16;
