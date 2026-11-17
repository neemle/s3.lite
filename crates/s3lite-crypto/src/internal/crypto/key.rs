//! PORT OF go-src/internal/crypto/key.go (181 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use hmac::KeyInit as _;
use rand::TryRng as _;
use super::*;
use crate::domain::kernel::global_context::GlobalContext;
use crate::prelude::*;
use crate::sio;
use crate::internal::logger;
use hmac::{Hmac, Mac};
use rand::Rng;
use sha2::Sha256; // Go: internal/hash/sha256 (drop-in sha256)

type HmacSha256 = Hmac<Sha256>;

// Go's path.Join + path.Clean (not provided by the Rust std lib).
pub fn path_Join(elem: &[&str]) -> String {
    let joined: Vec<&str> = elem.iter().cloned().filter(|e| !e.is_empty()).collect();
    if joined.is_empty() {
        return "".to_string();
    }
    path_Clean(&joined.join("/"))
}

pub fn path_Clean(p: &str) -> String {
    if p == "" {
        return ".".to_string();
    }
    let rooted = p.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(last) = stack.last() {
                    if *last != ".." {
                        stack.pop();
                        continue;
                    }
                }
                if !rooted {
                    stack.push("..");
                }
            }
            s => stack.push(s),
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
pub fn GenerateKey(extKey: &[u8], random: Option<&mut dyn std::io::Read>) -> ObjectKey {
    let mut key = ObjectKey::default();
    if extKey.len() != 32 {
        // safety check
        logger::CriticalIf(&GlobalContext, anyhow!("crypto: invalid key length"), &[]);
    }
    let mut nonce = [0u8; 32];
    match random {
        None => {
            rand::rngs::SysRng.try_fill_bytes(&mut nonce).expect("operating system randomness");
        }
        Some(r) => {
            if let Err(_) = r.read_exact(&mut nonce) {
                logger::CriticalIf(&GlobalContext, anyhow::Error::new(SseError::OutOfEntropy), &[]);
            }
        }
    }

    const Context: &str = "object-encryption-key generation";
    let mut mac = HmacSha256::new_from_slice(extKey).unwrap();
    mac.update(Context.as_bytes());
    mac.update(&nonce);
    key.0.copy_from_slice(&mac.finalize().into_bytes());
    key
}

// GenerateIV generates a new random 256 bit IV from the provided source
// of randomness. If random is nil the default PRNG of the system
// (crypto/rand) is used.
pub fn GenerateIV(random: Option<&mut dyn std::io::Read>) -> [u8; 32] {
    let mut iv = [0u8; 32];
    match random {
        None => {
            rand::rngs::SysRng.try_fill_bytes(&mut iv).expect("operating system randomness");
        }
        Some(r) => {
            if let Err(_) = r.read_exact(&mut iv) {
                logger::CriticalIf(&GlobalContext, anyhow::Error::new(SseError::OutOfEntropy), &[]);
            }
        }
    }
    iv
}

// SealedKey represents a sealed object key. It can be stored
// at an untrusted location.
#[derive(Clone)]
pub struct SealedKey {
    pub Key: [u8; 64],      // The encrypted and authenticated object-key.
    pub IV: [u8; 32],       // The random IV used to encrypt the object-key.
    pub Algorithm: String, // The sealing algorithm used to encrypt the object key.
}

impl Default for SealedKey {
    fn default() -> Self {
        SealedKey { Key: [0u8; 64], IV: [0u8; 32], Algorithm: String::new() }
    }
}

impl ObjectKey {
    // Seal encrypts the ObjectKey using the 256 bit external key and IV. The sealed
    // key is also cryptographically bound to the object's path (bucket/object) and the
    // domain (SSE-C or SSE-S3).
    pub fn Seal(&self, extKey: &[u8], iv: [u8; 32], domain: &str, bucket: &str, object: &str) -> SealedKey {
        if extKey.len() != 32 {
            logger::CriticalIf(&GlobalContext, anyhow!("crypto: invalid key length"), &[]);
        }
        let mut sealingKey = [0u8; 32];
        let mut encryptedKey: Vec<u8> = Vec::new();
        let mut mac = HmacSha256::new_from_slice(extKey).unwrap();
        mac.update(&iv);
        mac.update(domain.as_bytes());
        mac.update(SealAlgorithm.as_bytes());
        mac.update(path_Join(&[bucket, object]).as_bytes()); // use path.Join for canonical 'bucket/object'
        sealingKey.copy_from_slice(&mac.finalize().into_bytes());
        let mut src = std::io::Cursor::new(self.0.to_vec());
        match sio::Encrypt(&mut encryptedKey, &mut src, sio::Config { Key: sealingKey.to_vec(), ..Default::default() }) {
            Ok(n) if n == 64 => {}
            _ => {
                logger::CriticalIf(&GlobalContext, anyhow!("Unable to generate sealed key"), &[]);
            }
        }
        let mut sealedKey = SealedKey {
            IV: iv,
            Algorithm: SealAlgorithm.to_string(),
            ..Default::default()
        };
        let n = std::cmp::min(sealedKey.Key.len(), encryptedKey.len());
        sealedKey.Key[..n].copy_from_slice(&encryptedKey[..n]);
        sealedKey
    }

    // Unseal decrypts a sealed key using the 256 bit external key. Since the sealed key
    // may be cryptographically bound to the object's path the same bucket/object as during sealing
    // must be provided. On success the ObjectKey contains the decrypted sealed key.
    pub fn Unseal(&mut self, extKey: &[u8], sealedKey: &SealedKey, domain: &str, bucket: &str, object: &str) -> Result<()> {
        let unsealConfig: sio::Config;
        match sealedKey.Algorithm.as_str() {
            SealAlgorithm => {
                let mut mac = HmacSha256::new_from_slice(extKey).unwrap();
                mac.update(&sealedKey.IV);
                mac.update(domain.as_bytes());
                mac.update(SealAlgorithm.as_bytes());
                mac.update(path_Join(&[bucket, object]).as_bytes()); // use path.Join for canonical 'bucket/object'
                unsealConfig = sio::Config { MinVersion: sio::Version20, Key: mac.finalize().into_bytes().to_vec(), ..Default::default() };
            }
            InsecureSealAlgorithm => {
                use sha2::Digest;
                let mut sha = Sha256::new();
                sha.update(extKey);
                sha.update(&sealedKey.IV);
                unsealConfig = sio::Config { MinVersion: sio::Version10, Key: sha.finalize().to_vec(), ..Default::default() };
            }
            _ => {
                return Err(Errorf(format!("The sealing algorithm '{}' is not supported", sealedKey.Algorithm)).into());
            }
        }

        let out = sio::DecryptBuffer(Vec::new(), &sealedKey.Key, unsealConfig);
        let out = match out {
            Ok(o) if o.len() == 32 => o,
            _ => return Err(anyhow::Error::new(SseError::SecretKeyMismatch).into()),
        };
        // DARE v1 may allocate a new buffer instead of reusing key's backing array.
        self.0.copy_from_slice(&out);
        Ok(())
    }

    // DerivePartKey derives an unique 256 bit key from an ObjectKey and the part index.
    pub fn DerivePartKey(&self, id: u32) -> [u8; 32] {
        let mut partKey = [0u8; 32];
        let bin = id.to_le_bytes();

        let mut mac = HmacSha256::new_from_slice(&self.0).unwrap();
        mac.update(&bin);
        partKey.copy_from_slice(&mac.finalize().into_bytes());
        partKey
    }

    // SealETag seals the etag using the object key.
    // It does not encrypt empty ETags because such ETags indicate
    // that the S3 client hasn't sent an ETag = MD5(object) and
    // the backend can pick an ETag value.
    pub fn SealETag(&self, etag: &[u8]) -> Vec<u8> {
        if etag.len() == 0 {
            // don't encrypt empty ETag - only if client sent ETag = MD5(object)
            return etag.to_vec();
        }
        let mut buffer: Vec<u8> = Vec::new();
        let mut mac = HmacSha256::new_from_slice(&self.0).unwrap();
        mac.update(b"SSE-etag");
        let mut src = std::io::Cursor::new(etag.to_vec());
        if let Err(_) = sio::Encrypt(&mut buffer, &mut src, sio::Config { Key: mac.finalize().into_bytes().to_vec(), ..Default::default() }) {
            logger::CriticalIf(&GlobalContext, anyhow!("Unable to encrypt ETag using object key"), &[]);
        }
        buffer
    }

    // UnsealETag unseals the etag using the provided object key.
    // It does not try to decrypt the ETag if len(etag) == 16
    // because such ETags indicate that the S3 client hasn't sent
    // an ETag = MD5(object) and the backend has picked an ETag value.
    pub fn UnsealETag(&self, etag: &[u8]) -> Result<Vec<u8>> {
        if !IsETagSealed(etag) {
            return Ok(etag.to_vec());
        }
        let mut mac = HmacSha256::new_from_slice(&self.0).unwrap();
        mac.update(b"SSE-etag");
        sio::DecryptBuffer(Vec::with_capacity(etag.len()), etag, sio::Config { Key: mac.finalize().into_bytes().to_vec(), ..Default::default() })
    }
}
