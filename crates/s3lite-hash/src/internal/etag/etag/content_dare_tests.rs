//! The ETag helpers a request path uses: Content-MD5, the multipart digest, the header round trip,
//! the strict and the lenient parser, and the DARE 1.0 / 2.0 decryption of an encrypted ETag.
use super::*;
use aes_gcm::aead::{Aead, KeyInit};
use hmac::{Hmac, Mac};

#[path = "content_dare_tests/content_md5_etags.rs"]
mod content_md5_etags;
#[path = "content_dare_tests/content_dare_packages.rs"]
mod content_dare_packages;
