//! A naming fake and the encryption package of node 3 section 3, built here from the specification.

use super::spelled;
use crate::V1Transform;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use hmac::{Hmac, Mac};
use s3lite_ports::ports::transform::InternalKeys;
use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, Entries, Erasure, ObjectAddress, ObjectVersion, Parts, SecretKey,
    StoredNames, VersionId,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const AES: u8 = 0x00;
pub const CHACHA: u8 = 0x01;
pub const DARE_1: u8 = 0x10;
pub const DARE_2: u8 = 0x20;

pub const HERE: ObjectAddress<'static> = ObjectAddress {
    bucket: "photos",
    object: "2026/cat.txt",
};

/// Bytes of this test process for one label: the tests write no key down.
pub fn fresh(label: &str) -> [u8; 32] {
    Sha256::digest(format!("{label} {}", std::process::id())).into()
}

pub fn external() -> SecretKey {
    SecretKey(fresh("external key"))
}

pub fn object_key() -> SecretKey {
    SecretKey(fresh("object key"))
}

struct Names(StoredNames);

impl InternalKeys for Names {
    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str> {
        ["x-s3lite-internal-", spelled("x-{v}-internal-"), "x-acme-internal-"]
            .iter()
            .find_map(|prefix| {
                let (start, rest) = metadata_key.split_at_checked(prefix.len())?;
                start.eq_ignore_ascii_case(prefix).then_some(rest)
            })
    }

    fn names(&self) -> &StoredNames {
        &self.0
    }
}

pub fn transform_named(vendor: &str, capitalised_vendor: &str) -> V1Transform {
    V1Transform::new(Arc::new(Names(StoredNames {
        vendor: vendor.to_string(),
        system_directory: format!(".{vendor}.sys"),
        internal_prefix: format!("x-{vendor}-internal-"),
        internal_prefix_capitalised: format!("X-{capitalised_vendor}-Internal-"),
        user_prefix: format!("x-{vendor}-meta-"),
        multipart_checksum_key: format!("x-{vendor}-multipart-checksum"),
        multipart_checksum_type_key: format!("x-{vendor}-multipart-checksum-type"),
    })))
}

pub fn transform() -> V1Transform {
    transform_named("s3lite", "S3lite")
}

pub fn entries(pairs: &[(&str, &str)]) -> Entries {
    let owned = |(name, value): &(&str, &str)| (name.as_bytes().to_vec(), value.as_bytes().to_vec());
    pairs.iter().map(owned).collect()
}

/// A version of one data shard; what a test cares about it sets afterwards.
pub fn version() -> ObjectVersion {
    ObjectVersion {
        id: VersionId::default(),
        data_dir: DataDirId::default(),
        erasure: Erasure {
            coding: CodingAlgorithm::ReedSolomon,
            checksum: ChecksumAlgorithm::HighwayStreaming,
            data_shards: 1,
            parity_shards: 0,
            block_size: 1 << 20,
            shard_index: 1,
            distribution: vec![1],
        },
        parts: Parts::default(),
        size: 0,
        modified_ns: 1,
        system: None,
        user: None,
    }
}

pub fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256>>::new_from_slice(key).expect("key");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn seal(cipher: u8, key: &[u8; 32], nonce: &[u8; 12], payload: Payload<'_, '_>) -> Vec<u8> {
    let sealed = if cipher == AES {
        aes_gcm::Aes256Gcm::new(key.into()).encrypt(nonce.into(), payload)
    } else {
        chacha20poly1305::ChaCha20Poly1305::new(key.into()).encrypt(nonce.into(), payload)
    };
    sealed.expect("seal")
}

fn open(cipher: u8, key: &[u8; 32], nonce: &[u8; 12], payload: Payload<'_, '_>) -> Vec<u8> {
    let opened = if cipher == AES {
        aes_gcm::Aes256Gcm::new(key.into()).decrypt(nonce.into(), payload)
    } else {
        chacha20poly1305::ChaCha20Poly1305::new(key.into()).decrypt(nonce.into(), payload)
    };
    opened.expect("open")
}

/// One final package with sequence number 0.
pub fn seal_package(version: u8, cipher: u8, key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let mut header = [0x5Au8; 16];
    header[0] = version;
    header[1] = cipher;
    header[2..4].copy_from_slice(&u16::try_from(plain.len() - 1).expect("short").to_le_bytes());
    if version == DARE_1 {
        header[4..8].copy_from_slice(&[0; 4]);
    } else {
        header[4] |= 0x80;
    }
    let nonce: [u8; 12] = header[4..16].try_into().expect("nonce");
    let payload = Payload {
        msg: plain,
        aad: &header[..4],
    };
    let sealed = seal(cipher, key, &nonce, payload);
    [header.to_vec(), sealed].concat()
}

/// Opens a stream of one final DARE 2.0 package.
pub fn open_package(key: &[u8; 32], stream: &[u8]) -> Vec<u8> {
    assert_eq!(stream[0], DARE_2, "written form");
    assert_eq!(stream[4] & 0x80, 0x80, "final package");
    let length = usize::from(u16::from_le_bytes([stream[2], stream[3]])) + 1;
    assert_eq!(stream.len(), 16 + length + 16, "one package");
    let nonce: [u8; 12] = stream[4..16].try_into().expect("nonce");
    let payload = Payload {
        msg: &stream[16..],
        aad: &stream[..4],
    };
    open(stream[1], key, &nonce, payload)
}
