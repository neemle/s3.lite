//! `pkg::encrypt`: header marshalling of the server side encryption variants.
use base64::Engine as _;
use md5::Digest;
use s3lite_s3client::encrypt::*;
use std::collections::HashMap;

fn marshal(s: &ServerSide) -> HashMap<String, String> {
    let mut h = HashMap::new();
    s.marshal(&mut h);
    h
}

#[test]
fn sse_s3_sets_the_generic_header() {
    let s = new_sse();
    assert_eq!(s.type_(), S3);
    assert_eq!(s.type_().string(), "S3");
    assert_eq!(s.get_key_id(), "");
    assert_eq!(marshal(&s), HashMap::from([(SSE_GENERIC_HEADER.to_string(), "AES256".to_string())]));
}

#[test]
fn sse_kms_carries_key_id_and_sorted_context() {
    let ctx: HashMap<String, String> = [("b".to_string(), "2".to_string()), ("a".to_string(), "1".to_string())].into();
    let s = new_ssekms("key-1", &ctx).unwrap();
    assert_eq!(s.type_(), KMS);
    assert_eq!(s.type_().string(), "KMS");
    assert_eq!(s.get_key_id(), "key-1");
    let h = marshal(&s);
    assert_eq!(h[SSE_GENERIC_HEADER], "aws:kms");
    assert_eq!(h[SSE_KMS_KEY_ID], "key-1");
    // base64 of {"a":"1","b":"2"}
    assert_eq!(h[SSE_ENCRYPTION_CONTEXT], "eyJhIjoiMSIsImIiOiIyIn0=");
    // owned map and Option inputs behave the same
    assert_eq!(new_ssekms("key-1", ctx.clone()).unwrap(), s);
    assert_eq!(new_ssekms("key-1", Some(ctx)).unwrap(), s);
    // no key id and no context: only the algorithm header
    let plain = new_ssekms("", None::<HashMap<String, String>>).unwrap();
    assert_eq!(marshal(&plain), HashMap::from([(SSE_GENERIC_HEADER.to_string(), "aws:kms".to_string())]));
}

#[test]
fn sse_c_requires_a_256_bit_key_and_marshals_key_and_md5() {
    assert!(new_ssec(&[0u8; 31]).is_err());
    assert!(new_ssec(&[0u8; 33]).is_err());
    let key = [7u8; 32];
    let s = new_ssec(&key).unwrap();
    assert_eq!(s.type_(), SSEC);
    assert_eq!(s.type_().string(), "SSE-C");
    assert_eq!(s.get_key_id(), "");
    let h = marshal(&s);
    assert_eq!(h[SSE_CUSTOMER_ALGORITHM], "AES256");
    assert_eq!(h[SSE_CUSTOMER_KEY], base64::engine::general_purpose::STANDARD.encode(key));
    assert_eq!(h.len(), 3);
    let sum = md5::Md5::digest(key);
    assert_eq!(h[SSE_CUSTOMER_KEY_MD5], base64::engine::general_purpose::STANDARD.encode(sum));
}

#[test]
fn copy_source_variant_uses_the_copy_header_names_and_round_trips() {
    let s = new_ssec(&[1u8; 32]).unwrap();
    let c = sse_copy(s.clone());
    assert_ne!(c, s);
    assert_eq!(c.type_(), SSEC);
    let h = marshal(&c);
    assert!(h.contains_key(SSE_COPY_CUSTOMER_ALGORITHM) && h.contains_key(SSE_COPY_CUSTOMER_KEY) && h.contains_key(SSE_COPY_CUSTOMER_KEY_MD5));
    assert!(!h.contains_key(SSE_CUSTOMER_KEY));
    assert_eq!(sse(Some(c)), Some(s.clone()));
    assert_eq!(sse(Some(s.clone())), Some(s));
    assert_eq!(sse(None), None);
    // other kinds pass through SSECopy unchanged
    assert_eq!(sse_copy(new_sse()), new_sse());
}

#[test]
fn marshal_to_visits_every_header() {
    let mut seen = Vec::new();
    new_ssec(&[2u8; 32]).unwrap().marshal_to(|k, v| seen.push((k.to_string(), v.to_string())));
    seen.sort();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].0, SSE_CUSTOMER_ALGORITHM);
    assert_eq!(DEFAULT_PBKDF2_ITERATIONS, 4096);
}
