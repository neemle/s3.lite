//! `pkg::encrypt`: header marshalling of the server side encryption variants.
use base64::Engine as _;
use md5::Digest;
use s3lite_s3client::encrypt::*;
use std::collections::HashMap;

fn marshal(s: &ServerSide) -> HashMap<String, String> {
    let mut h = HashMap::new();
    s.Marshal(&mut h);
    h
}

#[test]
fn sse_s3_sets_the_generic_header() {
    let s = NewSSE();
    assert_eq!(s.Type(), S3);
    assert_eq!(s.Type().String(), "S3");
    assert_eq!(s.GetKeyID(), "");
    assert_eq!(marshal(&s), HashMap::from([(SseGenericHeader.to_string(), "AES256".to_string())]));
}

#[test]
fn sse_kms_carries_key_id_and_sorted_context() {
    let ctx: HashMap<String, String> = [("b".to_string(), "2".to_string()), ("a".to_string(), "1".to_string())].into();
    let s = NewSSEKMS("key-1", &ctx).unwrap();
    assert_eq!(s.Type(), KMS);
    assert_eq!(s.Type().String(), "KMS");
    assert_eq!(s.GetKeyID(), "key-1");
    let h = marshal(&s);
    assert_eq!(h[SseGenericHeader], "aws:kms");
    assert_eq!(h[SseKmsKeyID], "key-1");
    // base64 of {"a":"1","b":"2"}
    assert_eq!(h[SseEncryptionContext], "eyJhIjoiMSIsImIiOiIyIn0=");
    // owned map and Option inputs behave the same
    assert_eq!(NewSSEKMS("key-1", ctx.clone()).unwrap(), s);
    assert_eq!(NewSSEKMS("key-1", Some(ctx)).unwrap(), s);
    // no key id and no context: only the algorithm header
    let plain = NewSSEKMS("", None::<HashMap<String, String>>).unwrap();
    assert_eq!(marshal(&plain), HashMap::from([(SseGenericHeader.to_string(), "aws:kms".to_string())]));
}

#[test]
fn sse_c_requires_a_256_bit_key_and_marshals_key_and_md5() {
    assert!(NewSSEC(&[0u8; 31]).is_err());
    assert!(NewSSEC(&[0u8; 33]).is_err());
    let key = [7u8; 32];
    let s = NewSSEC(&key).unwrap();
    assert_eq!(s.Type(), SSEC);
    assert_eq!(s.Type().String(), "SSE-C");
    assert_eq!(s.GetKeyID(), "");
    let h = marshal(&s);
    assert_eq!(h[SseCustomerAlgorithm], "AES256");
    assert_eq!(h[SseCustomerKey], base64::engine::general_purpose::STANDARD.encode(key));
    assert_eq!(h.len(), 3);
    let sum = md5::Md5::digest(key);
    assert_eq!(h[SseCustomerKeyMD5], base64::engine::general_purpose::STANDARD.encode(sum));
}

#[test]
fn copy_source_variant_uses_the_copy_header_names_and_round_trips() {
    let s = NewSSEC(&[1u8; 32]).unwrap();
    let c = SSECopy(s.clone());
    assert_ne!(c, s);
    assert_eq!(c.Type(), SSEC);
    let h = marshal(&c);
    assert!(h.contains_key(SseCopyCustomerAlgorithm) && h.contains_key(SseCopyCustomerKey) && h.contains_key(SseCopyCustomerKeyMD5));
    assert!(!h.contains_key(SseCustomerKey));
    assert_eq!(SSE(Some(c)), Some(s.clone()));
    assert_eq!(SSE(Some(s.clone())), Some(s));
    assert_eq!(SSE(None), None);
    // other kinds pass through SSECopy unchanged
    assert_eq!(SSECopy(NewSSE()), NewSSE());
}

#[test]
fn marshal_to_visits_every_header() {
    let mut seen = Vec::new();
    NewSSEC(&[2u8; 32]).unwrap().MarshalTo(|k, v| seen.push((k.to_string(), v.to_string())));
    seen.sort();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].0, SseCustomerAlgorithm);
    assert_eq!(DefaultPbkdf2Iterations, 4096);
}
