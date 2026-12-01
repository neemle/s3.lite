//! The legacy password protected payload: salt | algorithm id | nonce | DARE stream, the key derived with argon2id or PBKDF2.
use super::*;

/// The label of a payload: the 32 byte salt, the algorithm id and the 8 byte nonce.
fn label(salt: &[u8], id: u8, nonce: &[u8]) -> Vec<u8> {
    let mut out = salt.to_vec();
    out.push(id);
    out.extend_from_slice(nonce);
    out
}

/// Write a payload the way the legacy writer did: the derived key seals `plain` with the same sio stream.
fn payload(password: &str, salt: &[u8], id: u8, nonce: &[u8], plain: &[u8]) -> Vec<u8> {
    let cipher = PayloadCipher::from_id(id).expect("a known algorithm id");
    let key = cipher.derive_key(password.as_bytes(), salt);
    let mut encrypted = Vec::new();
    cipher.stream(&key).encrypt_reader(std::io::Cursor::new(plain.to_vec()), nonce, None).read_to_end(&mut encrypted).expect("the sio stream encrypts the payload");
    let mut out = label(salt, id, nonce);
    out.extend_from_slice(&encrypted);
    out
}

const SALT: &[u8] = b"0123456789abcdef0123456789abcdef";
const NONCE: &[u8] = b"12345678";

#[test]
fn a_payload_is_recognized_by_the_algorithm_id_behind_the_salt() {
    assert!(!is_encrypted(&[]), "nothing is not a payload");
    assert!(!is_encrypted(&[0u8; SALT_SIZE]), "a salt alone carries no algorithm id");

    for id in [0x00u8, 0x01, 0x02] {
        assert!(is_encrypted(&label(SALT, id, NONCE)), "{id:02x} is a known algorithm");
    }
    for id in [0x03u8, 0x80, 0xff] {
        assert!(!is_encrypted(&label(SALT, id, NONCE)), "{id:02x} names no algorithm");
    }
}

#[test]
fn the_algorithm_id_names_the_cipher() {
    assert!(matches!(PayloadCipher::from_id(0x00).expect("argon2id + AES-GCM"), PayloadCipher::Argon2AesGcm));
    assert!(matches!(PayloadCipher::from_id(0x01).expect("argon2id + ChaCha20-Poly1305"), PayloadCipher::Argon2ChaCha20Poly1305));
    assert!(matches!(PayloadCipher::from_id(0x02).expect("pbkdf2 + AES-GCM"), PayloadCipher::Pbkdf2AesGcm));

    let error = PayloadCipher::from_id(0x03).err().expect("an id that names no cipher");
    assert_eq!(error.to_string(), "payload: invalid encryption algorithm ID");
}

#[test]
fn a_payload_without_a_full_label_has_no_header() {
    for short in [Vec::new(), SALT.to_vec(), label(SALT, 0x02, &NONCE[..7])] {
        let error = decrypt_data("a-password", short.as_slice()).err().expect("a truncated label");
        assert_eq!(error.to_string(), "payload: data stream contains unexpected header", "{} bytes are not a label", short.len());
    }
}

#[test]
fn a_payload_with_an_unknown_cipher_is_refused_before_the_key_is_derived() {
    let data = label(SALT, 0x03, NONCE);
    let error = decrypt_data("a-password", data.as_slice()).err().expect("an unknown algorithm id");
    assert_eq!(error.to_string(), "payload: invalid encryption algorithm ID");
}

#[test]
fn a_fips_payload_round_trips_with_the_password_that_wrote_it() {
    let plain = b"the root credential of the legacy IAM object";
    let data = payload("correct horse", SALT, 0x02, NONCE, plain);
    assert!(is_encrypted(&data), "a written payload is recognized as encrypted");
    assert_eq!(decrypt_data("correct horse", data.as_slice()).expect("the same password"), plain);
}

#[test]
fn an_argon2id_payload_round_trips_with_the_password_that_wrote_it() {
    for id in [0x00u8, 0x01] {
        let data = payload("battery staple", SALT, id, NONCE, b"legacy config object");
        assert_eq!(decrypt_data("battery staple", data.as_slice()).expect("the same password"), b"legacy config object", "algorithm {id:02x}");
    }
}

#[test]
fn another_password_or_a_tampered_stream_is_not_authentic() {
    let data = payload("correct horse", SALT, 0x02, NONCE, b"secret bytes");

    let error = decrypt_data("wrong horse", data.as_slice()).err().expect("another password");
    assert_eq!(error.to_string(), "sio: data is not authentic");

    let mut tampered = data.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    let error = decrypt_data("correct horse", tampered.as_slice()).err().expect("a flipped tag byte");
    assert_eq!(error.to_string(), "sio: data is not authentic");

    // The label is right, but the sealed body is shorter than one sio fragment.
    let truncated = payload("correct horse", SALT, 0x02, NONCE, b"secret bytes");
    let error = decrypt_data("correct horse", &truncated[..truncated.len() - 4]).err().expect("a cut body");
    assert_eq!(error.to_string(), "sio: data is not authentic");
}

#[test]
fn the_derived_key_depends_on_both_the_password_and_the_salt() {
    let a = pbkdf2_id_key(b"same", SALT);
    let b = pbkdf2_id_key(b"same", SALT);
    assert_eq!(a, b, "the same password and salt derive the same key");
    assert_ne!(a, pbkdf2_id_key(b"other", SALT), "another password derives another key");
    assert_ne!(a, pbkdf2_id_key(b"same", b"fedcba9876543210fedcba9876543210"), "another salt derives another key");
}