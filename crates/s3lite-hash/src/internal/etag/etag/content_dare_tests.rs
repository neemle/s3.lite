//! The ETag helpers a request path uses: Content-MD5, the multipart digest, the header round trip,
//! the strict and the lenient parser, and the DARE 1.0 / 2.0 decryption of an encrypted ETag.
use super::*;
use aes_gcm::aead::{Aead, KeyInit};
use hmac::{Hmac, Mac};

const HEX32: &str = "0123456789abcdef0123456789abcdef";

fn headers(pairs: &[(http::HeaderName, http::HeaderValue)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(name.clone(), value.clone());
    }
    map
}

fn md5_of(parts: &[&[u8]]) -> Vec<u8> {
    let mut hasher = md5::Md5::new();
    for part in parts {
        md5::Digest::update(&mut hasher, part);
    }
    md5::Digest::finalize(hasher).to_vec()
}

fn with_suffix(prefix: u8, suffix: &str) -> ETag {
    let mut bytes = vec![prefix; 16];
    bytes.extend_from_slice(suffix.as_bytes());
    ETag(bytes)
}

#[test]
fn a_missing_content_md5_is_no_etag_and_no_error() {
    let empty = http::HeaderMap::new();
    assert!(from_content_md5(&empty).unwrap().is_empty());
    assert!(!content_md5_requested(&empty));
}

#[test]
fn a_content_md5_that_carries_no_value_is_an_error() {
    let blank = headers(&[(CONTENT_MD5, http::HeaderValue::from_static(""))]);
    assert_eq!(from_content_md5(&blank).unwrap_err().to_string(), "etag: content-md5 is set but contains no value");
    assert!(content_md5_requested(&blank));

    let not_a_string = headers(&[(CONTENT_MD5, http::HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap())]);
    assert_eq!(from_content_md5(&not_a_string).unwrap_err().to_string(), "etag: content-md5 is set but contains no value");
}

#[test]
fn a_content_md5_that_is_not_base64_keeps_the_decoder_error() {
    let map = headers(&[(CONTENT_MD5, http::HeaderValue::from_static("%%%"))]);
    let error = from_content_md5(&map).unwrap_err();
    assert!(error.downcast_ref::<base64::DecodeError>().is_some(), "{error}");
}

#[test]
fn a_content_md5_that_is_not_sixteen_bytes_is_rejected() {
    let short = base64::engine::general_purpose::STANDARD.encode([7u8; 15]);
    let map = headers(&[(CONTENT_MD5, http::HeaderValue::from_str(&short).unwrap())]);
    assert_eq!(from_content_md5(&map).unwrap_err().to_string(), "etag: invalid content-md5");
}

#[test]
fn a_content_md5_becomes_the_etag() {
    let value = base64::engine::general_purpose::STANDARD.encode([7u8; 16]);
    let map = headers(&[(CONTENT_MD5, http::HeaderValue::from_str(&value).unwrap())]);
    assert_eq!(from_content_md5(&map).unwrap(), ETag(vec![7u8; 16]));
}

#[test]
fn an_empty_list_has_no_multipart_etag() {
    assert!(multipart(&[]).is_empty());
}

#[test]
fn encrypted_and_multipart_etags_are_left_out_of_the_digest() {
    let one = ETag(vec![1u8; 16]);
    let two = ETag(vec![2u8; 16]);
    let encrypted = ETag(vec![3u8; 32]);
    let nested = with_suffix(4, "-2");
    let got = multipart(&[one.clone(), encrypted, two.clone(), nested]);
    assert_eq!(got.string(), hex::encode(md5_of(&[&one[..], &two[..]])) + "-2");
}

#[test]
fn a_list_that_keeps_nothing_digests_the_empty_input() {
    assert_eq!(multipart(&[ETag(vec![3u8; 32])]).string(), "d41d8cd98f00b204e9800998ecf8427e-0");
}

#[test]
fn set_writes_the_quoted_etag() {
    let etag = ETag(vec![9u8; 16]);
    let mut map = http::HeaderMap::new();
    set(&etag, &mut map);
    assert_eq!(map[http::header::ETAG], http::HeaderValue::from_str(&format!("\"{}\"", etag.string())).unwrap());
}

#[test]
fn set_says_nothing_when_the_etag_cannot_be_a_header_value() {
    let mut map = http::HeaderMap::new();
    set(&with_suffix(9, "-\u{1}"), &mut map);
    assert!(!map.contains_key(http::header::ETAG));
}

#[test]
fn get_needs_an_etag_header() {
    assert_eq!(get_value(&http::HeaderMap::new()).unwrap_err().to_string(), "etag: HTTP header does not contain an ETag");
}

#[test]
fn get_accepts_a_quoted_aws_etag() {
    let quoted = format!("\"{HEX32}-3\"");
    let map = headers(&[(http::header::ETAG, http::HeaderValue::from_str(&quoted).unwrap())]);
    let etag = get_value(&map).unwrap();
    assert_eq!(etag.parts(), 3);
    assert_eq!(etag.string(), HEX32.to_owned() + "-3");
}

#[test]
fn get_rejects_a_header_that_is_not_a_string() {
    let map = headers(&[(http::header::ETAG, http::HeaderValue::from_bytes(&[0xff]).unwrap())]);
    assert_eq!(get_value(&map).unwrap_err().to_string(), "etag: invalid length 0");
}

#[test]
fn equal_compares_the_raw_bytes() {
    assert!(equal(&ETag(vec![1u8; 16]), &ETag(vec![1u8; 16])));
    assert!(!equal(&ETag(vec![1u8; 16]), &with_suffix(1, "-1")));
}

#[test]
fn strict_parse_accepts_a_plain_and_a_quoted_aws_etag() {
    let raw = hex::decode(HEX32).unwrap();
    assert_eq!(parse(HEX32, true).unwrap(), ETag(raw.clone()));
    assert_eq!(parse(&format!("\"{HEX32}\""), true).unwrap(), ETag(raw));
}

#[test]
fn a_quote_that_does_not_wrap_the_whole_value_is_left_alone() {
    assert!(parse("\"", true).is_err());
    assert!(parse("\"abc", true).is_err());
}

#[test]
fn strict_parse_refuses_a_wrong_length_and_lenient_parse_accepts_it() {
    let short = "0123456789abcd";
    assert_eq!(parse(short, true).unwrap_err().to_string(), "etag: invalid length 7");
    assert_eq!(parse(short, false).unwrap(), ETag(hex::decode(short).unwrap()));
}

#[test]
fn a_non_hex_etag_keeps_the_hex_decoder_error() {
    let error = parse("zz", false).unwrap_err();
    assert!(error.downcast_ref::<hex::FromHexError>().is_some(), "{error}");

    let prefix = "z".repeat(32);
    let error = parse(&format!("{prefix}-1"), true).unwrap_err();
    assert!(error.downcast_ref::<hex::FromHexError>().is_some(), "{error}");
}

#[test]
fn a_multipart_etag_needs_a_thirty_two_character_prefix_and_a_part_number() {
    assert_eq!(parse("abc-1", true).unwrap_err().to_string(), "etag: invalid prefix length 3");
    assert_eq!(parse(&format!("{HEX32}-"), true).unwrap_err().to_string(), "etag: suffix is not a part number");
    assert_eq!(parse(&format!("{HEX32}-x"), true).unwrap_err().to_string(), "invalid digit found in string");
}

#[test]
fn strict_parse_bounds_the_part_number() {
    assert_eq!(parse(&format!("{HEX32}-0"), true).unwrap_err().to_string(), "etag: invalid part number 0");
    assert_eq!(parse(&format!("{HEX32}-10001"), true).unwrap_err().to_string(), "etag: invalid part number 10001");
    assert_eq!(parse(&format!("{HEX32}-10000"), true).unwrap().parts(), 10000);
    assert_eq!(parse(&format!("{HEX32}-0"), false).unwrap().parts(), 0);
    assert_eq!(parse(&format!("{HEX32}-10001"), false).unwrap().parts(), 10001);
}

#[test]
fn strict_parse_refuses_a_negative_part_number() {
    // An AWS S3 ETag has a part number in 1..=10000: a leading '-' is not a part number.
    // The strict parser is what get_value applies to the ETag header of a remote S3.
    assert_eq!(parse(&format!("{HEX32}--1"), true).unwrap_err().to_string(), "etag: invalid part number -1");
    assert_eq!(parse(&format!("{HEX32}--10001"), true).unwrap_err().to_string(), "etag: invalid part number -10001");
    // The lenient parser keeps accepting whatever integer it is given.
    assert_eq!(parse(&format!("{HEX32}--1"), false).unwrap().parts(), -1);
}

#[test]
fn parse_text_is_the_lenient_form() {
    let long = "0".repeat(40);
    assert_eq!(parse_text(&long).unwrap(), ETag(vec![0u8; 20]));
    assert!(parse(&long, true).is_err());
}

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