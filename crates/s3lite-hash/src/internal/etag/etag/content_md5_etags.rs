use super::*;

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
