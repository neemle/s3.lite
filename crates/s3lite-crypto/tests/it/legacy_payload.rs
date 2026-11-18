//! The legacy password protected payload: salt (32) | algorithm id (1) | nonce (8) | DARE stream.
//! The payloads are sealed here with the primitives the format is defined by (argon2id / PBKDF2 key derivation, the
//! DARE stream of the sio crate), so the reader is checked against an independent writer.
use hmac::{Hmac, KeyInit as _, Mac};
use s3lite_crypto::internal::crypto::legacy_payload::{decrypt_data, is_encrypted};
use s3lite_sio as sio;
use sha2::Sha256;
use std::io::{Cursor, Read};

const PASSWORD: &str = "rootuser:rootpassword";
const SALT: [u8; 32] = [0x5a; 32];
const NONCE: [u8; 8] = [0x07; 8];

const ARGON2_AES_GCM: u8 = 0x00;
const ARGON2_CHACHA20: u8 = 0x01;
const PBKDF2_AES_GCM: u8 = 0x02;

/// PBKDF2-HMAC-SHA256 with 8192 rounds, one 32 byte block, written with the textbook recurrence.
fn pbkdf2_key(password: &str, salt: &[u8]) -> [u8; 32] {
    let prf = |message: &[u8]| {
        let mut mac = Hmac::<Sha256>::new_from_slice(password.as_bytes()).unwrap();
        mac.update(message);
        mac.finalize().into_bytes()
    };
    let mut first_round = salt.to_vec();
    first_round.extend_from_slice(&1u32.to_be_bytes());
    let mut round = prf(&first_round);
    let mut key = [0u8; 32];
    key.copy_from_slice(&round);
    for _ in 1..8192 {
        round = prf(&round);
        key.iter_mut().zip(round.iter()).for_each(|(accumulated, byte)| *accumulated ^= byte);
    }
    key
}

fn argon2_key(password: &str, salt: &[u8]) -> [u8; 32] {
    let parameters = argon2::Params::new(64 * 1024, 1, 4, Some(32)).unwrap();
    let mut key = [0u8; 32];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, parameters).hash_password_into(password.as_bytes(), salt, &mut key).unwrap();
    key
}

/// The header of a payload: salt, algorithm id, nonce.
fn header(id: u8) -> Vec<u8> {
    [SALT.as_slice(), &[id], NONCE.as_slice()].concat()
}

fn seal(id: u8, password: &str, plaintext: &[u8]) -> Vec<u8> {
    let (key, algorithm) = match id {
        ARGON2_AES_GCM => (argon2_key(password, &SALT), sio::AES_256_GCM),
        ARGON2_CHACHA20 => (argon2_key(password, &SALT), sio::CHA_CHA20_POLY1305),
        PBKDF2_AES_GCM => (pbkdf2_key(password, &SALT), sio::AES_256_GCM),
        other => panic!("no such algorithm id {other}"),
    };
    let mut payload = header(id);
    algorithm.stream(&key).unwrap().encrypt_reader(Cursor::new(plaintext.to_vec()), &NONCE, None).read_to_end(&mut payload).unwrap();
    payload
}

fn open(payload: &[u8]) -> anyhow::Result<Vec<u8>> {
    decrypt_data(PASSWORD, Cursor::new(payload.to_vec()))
}

fn plaintext(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 31 % 251) as u8).collect()
}

#[test]
fn every_algorithm_round_trips_small_and_multi_package_payloads() {
    for (id, name) in [(ARGON2_AES_GCM, "argon2id + AES-GCM"), (ARGON2_CHACHA20, "argon2id + ChaCha20-Poly1305"), (PBKDF2_AES_GCM, "PBKDF2 + AES-GCM")] {
        for length in [0usize, 1, 200_000] {
            let data = plaintext(length);
            assert_eq!(open(&seal(id, PASSWORD, &data)).unwrap(), data, "{name}, {length} bytes");
        }
    }
}

#[test]
fn a_wrong_password_is_reported_as_inauthentic_data() {
    for id in [ARGON2_AES_GCM, ARGON2_CHACHA20, PBKDF2_AES_GCM] {
        let error = open(&seal(id, "rootuser:other", b"secret")).unwrap_err();
        assert_eq!(error.to_string(), "sio: data is not authentic", "id {id}");
    }
}

#[test]
fn a_header_cut_short_is_an_unexpected_header() {
    let full = header(ARGON2_AES_GCM);
    for length in [0usize, 1, 31, 32, 33, 40] {
        let error = open(&full[..length]).unwrap_err();
        assert_eq!(error.to_string(), "payload: data stream contains unexpected header", "{length} header bytes");
    }
}

#[test]
fn an_unknown_algorithm_id_is_refused_before_any_key_derivation() {
    for id in [0x03u8, 0x7f, 0xff] {
        let error = open(&[header(id), vec![0u8; 64]].concat()).unwrap_err();
        assert_eq!(error.to_string(), "payload: invalid encryption algorithm ID", "id {id:#x}");
    }
}

#[test]
fn a_flipped_or_truncated_stream_is_inauthentic() {
    let sealed = seal(PBKDF2_AES_GCM, PASSWORD, &plaintext(1000));
    let mut flipped = sealed.clone();
    let middle = sealed.len() / 2;
    flipped[middle] ^= 0x01;
    assert_eq!(open(&flipped).unwrap_err().to_string(), "sio: data is not authentic");
    assert_eq!(open(&sealed[..sealed.len() - 1]).unwrap_err().to_string(), "sio: data is not authentic");
}

#[test]
fn a_stream_cut_at_a_package_boundary_is_inauthentic_data() {
    // 41 header bytes, then the 64 KiB packages of 65536 + 16 bytes: the first one is complete but not the last one.
    let sealed = seal(ARGON2_AES_GCM, PASSWORD, &plaintext(200_000));
    assert_eq!(open(&sealed[..41 + 65_552]).unwrap_err().to_string(), "sio: data is not authentic");
}

#[test]
fn only_more_than_a_salt_followed_by_a_known_id_counts_as_encrypted() {
    let with_id = |id: u8, length: usize| {
        let mut data = vec![0u8; length];
        data[32] = id;
        data
    };
    for id in [ARGON2_AES_GCM, ARGON2_CHACHA20, PBKDF2_AES_GCM] {
        assert!(is_encrypted(&with_id(id, 33)), "id {id}");
    }
    assert!(!is_encrypted(&with_id(0x03, 33)), "unknown id");
    assert!(!is_encrypted(&vec![ARGON2_CHACHA20; 32]), "exactly the salt size");
    assert!(!is_encrypted(&[]));
}
