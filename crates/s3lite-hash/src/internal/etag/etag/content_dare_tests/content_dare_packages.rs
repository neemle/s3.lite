use super::*;

fn etag_key(secret: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(secret).expect("HMAC takes keys of any length");
    mac.update(b"SSE-etag");
    mac.finalize().into_bytes().into()
}

// A DARE package as the sio stream encoder writes it: header | ciphertext | tag, with the AEAD nonce
// taken from the header (DARE 2.0 mixes the sequence number into its last four bytes).
fn seal(key: &[u8; 32], version: u8, cipher: u8, seq: u32, nonce_field: &[u8; 12], payload: &[u8]) -> Vec<u8> {
    let mut header = [0u8; 16];
    header[0] = version;
    header[1] = cipher;
    header[2..4].copy_from_slice(&((payload.len() - 1) as u16).to_le_bytes());
    header[4..16].copy_from_slice(nonce_field);

    let mut aead_nonce = *nonce_field;
    if version == 0x20 {
        let last = u32::from_le_bytes([nonce_field[8], nonce_field[9], nonce_field[10], nonce_field[11]]) ^ seq;
        aead_nonce[8..12].copy_from_slice(&last.to_le_bytes());
    }
    let message = aes_gcm::aead::Payload { msg: payload, aad: &header[0..4] };
    let nonce = (&aead_nonce).into();
    let sealed = match cipher {
        0 => aes_gcm::Aes256Gcm::new(key.into()).encrypt(nonce, message),
        1 => chacha20poly1305::ChaCha20Poly1305::new(key.into()).encrypt(nonce, message),
        other => panic!("no such cipher suite {other}"),
    }
    .expect("sealing a package cannot fail");
    let mut package = header.to_vec();
    package.extend_from_slice(&sealed);
    package
}

// DARE 1.0 puts the sequence number in the first four header-nonce bytes.
fn v1_nonce(seq: u32, nonce: [u8; 8]) -> [u8; 12] {
    let mut field = [0u8; 12];
    field[0..4].copy_from_slice(&seq.to_le_bytes());
    field[4..].copy_from_slice(&nonce);
    field
}

const REF_NONCE: [u8; 12] = [0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb];
const PAYLOAD: &[u8] = b"1234567890abcdef";

#[test]
fn an_unencrypted_etag_passes_through_decrypt() {
    let etag = ETag(vec![7u8; 16]);
    assert_eq!(decrypt(b"secret", etag.clone()).unwrap(), etag);
}

#[test]
fn a_dare_1_0_package_with_aes_gcm_round_trips() {
    let key = etag_key(b"secret");
    let package = seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap(), ETag(PAYLOAD.to_vec()));
}

#[test]
fn a_dare_1_0_package_with_chacha20_poly1305_round_trips() {
    let key = etag_key(b"secret");
    let package = seal(&key, 0x10, 1, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap(), ETag(PAYLOAD.to_vec()));
}

#[test]
fn a_dare_1_0_sequence_that_does_not_match_the_stream_is_refused() {
    let key = etag_key(b"secret");
    let package = seal(&key, 0x10, 0, 1, &v1_nonce(1, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: sequence number mismatch");
}

#[test]
fn a_package_that_is_not_authentic_is_refused() {
    let key = etag_key(b"secret");
    let mut package = seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    package[16] ^= 0x01;
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: data is not authentic");
}

#[test]
fn a_package_whose_header_nonce_was_changed_is_not_authentic() {
    let key = etag_key(b"secret");
    let mut package = seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    package[12] ^= 0x01; // the nonce the header carries is the AEAD nonce
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: data is not authentic");
}

#[test]
fn an_unknown_dare_version_is_refused() {
    let key = etag_key(b"secret");
    let mut package = seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    package[0] = 0x30;
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: unsupported version");
}

#[test]
fn an_unknown_cipher_suite_is_refused() {
    let key = etag_key(b"secret");
    let mut package = seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    package[1] = 2;
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: unsupported cipher suite");
}

#[test]
fn a_package_that_promises_more_bytes_than_it_carries_is_refused() {
    let key = etag_key(b"secret");
    let mut package = seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    package[2..4].copy_from_slice(&100u16.to_le_bytes());
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: unexpected EOF");
}

#[test]
fn a_stream_that_ends_inside_a_header_is_refused() {
    let key = etag_key(b"secret");
    let mut stream = seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD);
    stream.extend_from_slice(&[0x10, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(decrypt(b"secret", ETag(stream)).unwrap_err().to_string(), "sio: unexpected EOF");
}

#[test]
fn a_dare_2_0_stream_of_one_final_package_round_trips() {
    let key = etag_key(b"secret");
    let mut final_nonce = REF_NONCE;
    final_nonce[0] |= 0x80;
    let package = seal(&key, 0x20, 0, 0, &final_nonce, PAYLOAD);
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap(), ETag(PAYLOAD.to_vec()));
}

#[test]
fn a_dare_2_0_stream_of_two_packages_round_trips_and_mixes_the_sequence_into_the_nonce() {
    let key = etag_key(b"secret");
    let big = vec![0x5au8; 1 << 16];
    let mut final_nonce = REF_NONCE;
    final_nonce[0] |= 0x80;
    let mut stream = seal(&key, 0x20, 0, 0, &REF_NONCE, &big);
    stream.extend_from_slice(&seal(&key, 0x20, 0, 1, &final_nonce, b"tail"));
    let decrypted = decrypt(b"secret", ETag(stream)).unwrap();
    assert_eq!(decrypted, ETag([big, b"tail".to_vec()].concat()));
}

#[test]
fn a_dare_2_0_package_that_is_not_final_must_carry_a_full_payload() {
    let key = etag_key(b"secret");
    let package = seal(&key, 0x20, 0, 0, &REF_NONCE, PAYLOAD);
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: payload too short");
}

#[test]
fn a_dare_2_0_stream_without_its_final_package_is_refused() {
    let key = etag_key(b"secret");
    let big = vec![0x5au8; 1 << 16];
    let package = seal(&key, 0x20, 0, 0, &REF_NONCE, &big);
    assert_eq!(decrypt(b"secret", ETag(package)).unwrap_err().to_string(), "sio: unexpected EOF");
}

#[test]
fn a_dare_2_0_package_that_changes_the_reference_nonce_is_refused() {
    let key = etag_key(b"secret");
    let big = vec![0x5au8; 1 << 16];
    let mut other_nonce = REF_NONCE;
    other_nonce[0] |= 0x80;
    other_nonce[5] ^= 0xff;
    let mut stream = seal(&key, 0x20, 0, 0, &REF_NONCE, &big);
    stream.extend_from_slice(&seal(&key, 0x20, 0, 1, &other_nonce, b"tail"));
    assert_eq!(decrypt(b"secret", ETag(stream)).unwrap_err().to_string(), "sio: sequence number mismatch");
}

#[test]
fn data_after_the_final_package_is_refused() {
    let key = etag_key(b"secret");
    let mut final_nonce = REF_NONCE;
    final_nonce[0] |= 0x80;
    let mut stream = seal(&key, 0x20, 0, 0, &final_nonce, PAYLOAD);
    stream.extend_from_slice(&seal(&key, 0x10, 0, 0, &v1_nonce(0, [1, 2, 3, 4, 5, 6, 7, 8]), PAYLOAD));
    assert_eq!(decrypt(b"secret", ETag(stream)).unwrap_err().to_string(), "sio: unexpected data after final package");
}
