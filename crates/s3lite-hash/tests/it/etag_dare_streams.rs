//! `etag::decrypt` over multi-package DARE streams: both versions, both ciphers, and every way a stored stream can be broken.
use aes_gcm::aead::{array::Array, Aead, KeyInit, Payload};
use s3lite_hash::internal::etag::{self, ETag};

const KEY: [u8; 32] = [5; 32];
const PACKAGE: usize = 1 << 16;

/// The key the ETag is sealed with: HMAC-SHA256 of the context under the object key.
fn sealing_key(key: &[u8]) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(key).unwrap();
    mac.update(b"SSE-etag");
    mac.finalize().into_bytes().into()
}

/// One package: `version` 0x10 carries the sequence number in the first four nonce bytes, 0x20 a random value shared by the
/// whole stream (the top bit of its first byte marks the final package) and mixes the sequence number into the AEAD nonce.
struct Package<'a> {
    version: u8,
    cipher: u8,
    seq: u32,
    nonce: [u8; 12],
    plain: &'a [u8],
}

impl Package<'_> {
    fn seal(&self) -> Vec<u8> {
        let mut header = vec![self.version, self.cipher];
        header.extend_from_slice(&((self.plain.len() - 1) as u16).to_le_bytes());
        header.extend_from_slice(&self.nonce);
        let mut aead_nonce = self.nonce;
        if self.version == 0x20 {
            let mixed = u32::from_le_bytes(self.nonce[8..12].try_into().unwrap()) ^ self.seq;
            aead_nonce[8..12].copy_from_slice(&mixed.to_le_bytes());
        }
        let nonce = Array::try_from(&aead_nonce[..]).unwrap();
        let message = Payload { msg: self.plain, aad: &header[0..4] };
        let dek = sealing_key(&KEY);
        let sealed = match self.cipher {
            0 => aes_gcm::Aes256Gcm::new_from_slice(&dek).unwrap().encrypt(&nonce, message).unwrap(),
            _ => chacha20poly1305::ChaCha20Poly1305::new_from_slice(&dek).unwrap().encrypt(&nonce, message).unwrap(),
        };
        [header, sealed].concat()
    }
}

fn nonce_v1(seq: u32) -> [u8; 12] {
    let mut nonce = [7u8; 12];
    nonce[..4].copy_from_slice(&seq.to_le_bytes());
    nonce
}

fn nonce_v2(final_package: bool) -> [u8; 12] {
    let mut nonce = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    if final_package {
        nonce[0] |= 0x80;
    }
    nonce
}

fn decrypt(raw: Vec<u8>) -> Result<Vec<u8>, String> {
    etag::decrypt(&KEY, ETag(raw)).map(|plain| plain.0).map_err(|error| error.to_string())
}

#[test]
fn a_stream_of_several_packages_decrypts_in_order() {
    let first = vec![0xaa; PACKAGE];
    let last = vec![0xbb; 100];
    for cipher in [0, 1] {
        let v2 = [
            Package { version: 0x20, cipher, seq: 0, nonce: nonce_v2(false), plain: &first }.seal(),
            Package { version: 0x20, cipher, seq: 1, nonce: nonce_v2(true), plain: &last }.seal(),
        ]
        .concat();
        assert_eq!(decrypt(v2).unwrap(), [first.clone(), last.clone()].concat(), "version 2.0, cipher {cipher}");

        let v1 = [
            Package { version: 0x10, cipher, seq: 0, nonce: nonce_v1(0), plain: &first[..40] }.seal(),
            Package { version: 0x10, cipher, seq: 1, nonce: nonce_v1(1), plain: &last }.seal(),
        ]
        .concat();
        assert_eq!(decrypt(v1).unwrap(), [first[..40].to_vec(), last.clone()].concat(), "version 1.0, cipher {cipher}");
    }
}

#[test]
fn a_package_out_of_sequence_is_refused() {
    let plain = [3u8; 32];
    let skipped = Package { version: 0x10, cipher: 0, seq: 1, nonce: nonce_v1(1), plain: &plain }.seal();
    assert!(decrypt(skipped).unwrap_err().contains("sequence number mismatch"));

    let first = vec![1u8; PACKAGE];
    let mut other_nonce = nonce_v2(true);
    other_nonce[5] ^= 1;
    let v2 = [
        Package { version: 0x20, cipher: 0, seq: 0, nonce: nonce_v2(false), plain: &first }.seal(),
        Package { version: 0x20, cipher: 0, seq: 1, nonce: other_nonce, plain: &plain }.seal(),
    ]
    .concat();
    assert!(decrypt(v2).unwrap_err().contains("sequence number mismatch"), "the packages of one stream share their nonce");
}

#[test]
fn only_the_final_package_may_be_short() {
    let short = [9u8; 32];
    let lone = Package { version: 0x20, cipher: 0, seq: 0, nonce: nonce_v2(false), plain: &short }.seal();
    assert!(decrypt(lone).unwrap_err().contains("payload too short"));
}

#[test]
fn a_version_two_stream_without_its_final_package_is_truncated() {
    let full = vec![1u8; PACKAGE];
    let cut = Package { version: 0x20, cipher: 0, seq: 0, nonce: nonce_v2(false), plain: &full }.seal();
    assert!(decrypt(cut).unwrap_err().contains("unexpected EOF"));
}

#[test]
fn bytes_after_the_final_package_or_a_partial_header_are_refused() {
    let plain = [4u8; 32];
    let sealed = Package { version: 0x20, cipher: 0, seq: 0, nonce: nonce_v2(true), plain: &plain }.seal();
    assert!(decrypt([sealed, vec![0u8; 5]].concat()).unwrap_err().contains("after final package"));

    let v1 = Package { version: 0x10, cipher: 0, seq: 0, nonce: nonce_v1(0), plain: &plain }.seal();
    let error = decrypt([v1.clone(), vec![0u8; 5]].concat()).unwrap_err();
    assert!(error.contains("unexpected EOF"), "version 1.0 has no final marker: five stray bytes are a cut header ({error})");
    assert_eq!(decrypt(v1).unwrap(), plain, "without the stray bytes the stream is whole");
}
