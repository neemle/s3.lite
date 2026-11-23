//! PORT OF go-src/internal/crypto/key.go (181 lines)
#![warn(unused_must_use)]
use hmac::KeyInit as _;
use rand::TryRng as _;
use anyhow::anyhow;
use crate::internal::crypto::key;
use crate::internal::crypto::error::{SseError, errorf};
use crate::internal::crypto::metadata::is_e_tag_sealed;
use crate::internal::crypto::sse::{INSECURE_SEAL_ALGORITHM, SEAL_ALGORITHM};
use crate::prelude::Result;
use base64::Engine as _;
use crate::internal::crypto::sse::Type as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::sio;
use crate::internal::logger;
use hmac::{Hmac, Mac};
use sha2::Sha256; // Go: internal/hash/sha256 (drop-in sha256)

type HmacSha256 = Hmac<Sha256>;

// HMAC-SHA256 under `key`; HMAC accepts a key of any length.
pub(crate) fn hmac_sha256(key: &[u8]) -> HmacSha256 {
    HmacSha256::new_from_slice(key).expect("HMAC accepts keys of any length")
}

// Go's path.Join + path.Clean (not provided by the Rust std lib).
pub fn path_join(element: &[&str]) -> String {
    let joined: Vec<&str> = element.iter().copied().filter(|part| !part.is_empty()).collect();
    if joined.is_empty() {
        return String::new();
    }
    path_clean(&joined.join("/"))
}

pub fn path_clean(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(last) = stack.last()
                    && *last != ".." {
                        stack.pop();
                        continue;
                    }
                if !rooted {
                    stack.push("..");
                }
            }
            segment => stack.push(segment),
        }
    }
    let out = stack.join("/");
    if rooted {
        format!("/{}", out)
    } else if out == "" {
        ".".to_string()
    } else {
        out
    }
}

// ObjectKey is a 256 bit secret key used to encrypt the object.
// It must never be stored in plaintext.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ObjectKey(pub [u8; 32]);

// GenerateKey generates a unique ObjectKey from a 256 bit external key
// and a source of randomness. If random is nil the default PRNG of the
// system (crypto/rand) is used.
pub fn generate_key(ext_key: &[u8], random: Option<&mut dyn std::io::Read>) -> ObjectKey {
    let mut key = ObjectKey::default();
    if ext_key.len() != 32 {
        // safety check
        logger::critical_if(&GLOBAL_CONTEXT, anyhow!("crypto: invalid key length"), &[]);
    }
    let mut nonce = [0u8; 32];
    match random {
        None => {
            rand::rngs::SysRng.try_fill_bytes(&mut nonce).expect("operating system randomness");
        }
        Some(random) => {
            if random.read_exact(&mut nonce).is_err() {
                logger::critical_if(&GLOBAL_CONTEXT, anyhow::Error::new(SseError::OutOfEntropy), &[]);
            }
        }
    }

    const CONTEXT: &str = "object-encryption-key generation";
    let mut mac = hmac_sha256(ext_key);
    mac.update(CONTEXT.as_bytes());
    mac.update(&nonce);
    key.0.copy_from_slice(&mac.finalize().into_bytes());
    key
}

// GenerateIV generates a new random 256 bit IV from the provided source
// of randomness. If random is nil the default PRNG of the system
// (crypto/rand) is used.
pub fn generate_iv(random: Option<&mut dyn std::io::Read>) -> [u8; 32] {
    let mut iv = [0u8; 32];
    match random {
        None => {
            rand::rngs::SysRng.try_fill_bytes(&mut iv).expect("operating system randomness");
        }
        Some(random) => {
            if random.read_exact(&mut iv).is_err() {
                logger::critical_if(&GLOBAL_CONTEXT, anyhow::Error::new(SseError::OutOfEntropy), &[]);
            }
        }
    }
    iv
}

// SealedKey represents a sealed object key. It can be stored
// at an untrusted location.
#[derive(Clone)]
pub struct SealedKey {
    pub key: [u8; 64],      // The encrypted and authenticated object-key.
    pub iv: [u8; 32],       // The random IV used to encrypt the object-key.
    pub algorithm: String, // The sealing algorithm used to encrypt the object key.
}

impl Default for SealedKey {
    fn default() -> Self {
        SealedKey { key: [0u8; 64], iv: [0u8; 32], algorithm: String::new() }
    }
}

// The bucket and object a sealed key is bound to: it can only be unsealed again for the same path.
#[derive(Clone, Copy, Debug)]
pub struct ObjectPath<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
}

impl ObjectKey {
    // Seal encrypts the ObjectKey using the 256 bit external key and IV. The sealed
    // key is also cryptographically bound to the object's path (bucket/object) and the
    // domain (SSE-C or SSE-S3).
    pub fn seal(&self, ext_key: &[u8], iv: [u8; 32], domain: &str, path: ObjectPath<'_>) -> SealedKey {
        if ext_key.len() != 32 {
            logger::critical_if(&GLOBAL_CONTEXT, anyhow!("crypto: invalid key length"), &[]);
        }
        let mut sealing_key = [0u8; 32];
        let mut encrypted_key: Vec<u8> = Vec::with_capacity(64);
        let mut mac = hmac_sha256(ext_key);
        mac.update(&iv);
        mac.update(domain.as_bytes());
        mac.update(SEAL_ALGORITHM.as_bytes());
        mac.update(path_join(&[path.bucket, path.object]).as_bytes()); // use path.Join for canonical 'bucket/object'
        sealing_key.copy_from_slice(&mac.finalize().into_bytes());
        let mut source = std::io::Cursor::new(self.0.to_vec());
        // Encrypting 32 bytes with a 32 byte key into memory cannot fail and yields one 64 byte DARE package.
        let key = sio::encrypt(&mut encrypted_key, &mut source, sio::Config { key: sealing_key.to_vec(), ..Default::default() })
            .ok()
            .and_then(|_| <[u8; 64]>::try_from(encrypted_key).ok())
            .expect("sealing an object key yields one 64 byte package");
        SealedKey { key, iv, algorithm: SEAL_ALGORITHM.to_string() }
    }

    // Unseal decrypts a sealed key using the 256 bit external key. Since the sealed key
    // may be cryptographically bound to the object's path the same bucket/object as during sealing
    // must be provided. On success the ObjectKey contains the decrypted sealed key.
    pub fn unseal(&mut self, ext_key: &[u8], sealed_key: &SealedKey, domain: &str, path: ObjectPath<'_>) -> Result<()> {
        let unseal_config: sio::Config = match sealed_key.algorithm.as_str() {
            SEAL_ALGORITHM => {
                let mut mac = hmac_sha256(ext_key);
                mac.update(&sealed_key.iv);
                mac.update(domain.as_bytes());
                mac.update(SEAL_ALGORITHM.as_bytes());
                mac.update(path_join(&[path.bucket, path.object]).as_bytes()); // use path.Join for canonical 'bucket/object'
                sio::Config { min_version: sio::VERSION20, key: mac.finalize().into_bytes().to_vec(), ..Default::default() }
            }
            INSECURE_SEAL_ALGORITHM => {
                use sha2::Digest;
                let mut sha = Sha256::new();
                sha.update(ext_key);
                sha.update(sealed_key.iv);
                sio::Config { min_version: sio::VERSION10, key: sha.finalize().to_vec(), ..Default::default() }
            }
            _ => {
                return Err(errorf(format!("The sealing algorithm '{}' is not supported", sealed_key.algorithm)).into());
            }
        };

        let unsealed = sio::decrypt_buffer(Vec::new(), sealed_key.key, unseal_config).map_err(|_| anyhow::Error::new(SseError::SecretKeyMismatch))?;
        // A 64 byte package that authenticates holds one payload of exactly 32 bytes.
        self.0.copy_from_slice(&unsealed);
        Ok(())
    }

    // DerivePartKey derives an unique 256 bit key from an ObjectKey and the part index.
    pub fn derive_part_key(&self, id: u32) -> [u8; 32] {
        let mut part_key = [0u8; 32];
        let bin = id.to_le_bytes();

        let mut mac = hmac_sha256(&self.0);
        mac.update(&bin);
        part_key.copy_from_slice(&mac.finalize().into_bytes());
        part_key
    }

    // SealETag seals the etag using the object key.
    // It does not encrypt empty ETags because such ETags indicate
    // that the S3 client hasn't sent an ETag = MD5(object) and
    // the backend can pick an ETag value.
    pub fn seal_e_tag(&self, etag: &[u8]) -> Vec<u8> {
        if etag.len() == 0 {
            // don't encrypt empty ETag - only if client sent ETag = MD5(object)
            return etag.to_vec();
        }
        let mut buffer: Vec<u8> = Vec::new();
        let mut mac = hmac_sha256(&self.0);
        mac.update(b"SSE-etag");
        let mut source = std::io::Cursor::new(etag.to_vec());
        sio::encrypt(&mut buffer, &mut source, sio::Config { key: mac.finalize().into_bytes().to_vec(), ..Default::default() }).expect("sealing an ETag");
        buffer
    }

    // UnsealETag unseals the etag using the provided object key.
    // It does not try to decrypt the ETag if len(etag) == 16
    // because such ETags indicate that the S3 client hasn't sent
    // an ETag = MD5(object) and the backend has picked an ETag value.
    pub fn unseal_e_tag(&self, etag: &[u8]) -> Result<Vec<u8>> {
        if !is_e_tag_sealed(etag) {
            return Ok(etag.to_vec());
        }
        let mut mac = hmac_sha256(&self.0);
        mac.update(b"SSE-etag");
        sio::decrypt_buffer(Vec::with_capacity(etag.len()), etag, sio::Config { key: mac.finalize().into_bytes().to_vec(), ..Default::default() })
    }
}
