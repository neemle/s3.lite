use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader, seal_e_tag, seal_e_tag_fn};
use s3lite_crypto::internal::crypto;
use s3lite_ctx::Ctx;
use s3lite_hash::internal::hash;
use std::sync::Arc;

fn hash_reader(data: &[u8], disable_md5: bool) -> Arc<hash::Reader> {
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
    let options = hash::Options { size: data.len() as i64, actual_size: data.len() as i64, disable_md5, ..Default::default() };
    Arc::new(hash::new_reader(&Ctx::background(), source, options).unwrap())
}

fn read_to_end(reader: &hash::Reader) {
    let mut buffer = [0u8; 64];
    while reader.read_shared(&mut buffer).unwrap() > 0 {}
}

/// A key of no secret, the same in every run.
fn test_key() -> crypto::ObjectKey {
    crypto::ObjectKey(std::array::from_fn(|index| index as u8 + 1))
}

#[test]
fn without_a_client_md5_the_etag_is_random_with_a_part_count() {
    let reader = new_put_obj_reader(hash_reader(b"abc", true));
    let etag = reader.md5_current_hex_string();
    assert_eq!(etag.len(), 34);
    assert!(etag.ends_with("-1"));
    assert_ne!(etag, reader.md5_current_hex_string(), "every call draws a new one");
}

#[test]
fn an_etag_is_sealed_with_the_object_key_unless_the_key_is_empty() {
    assert_eq!(seal_e_tag(crypto::ObjectKey::default(), b"md5"), b"md5");
    let sealed = seal_e_tag(test_key(), b"0123456789abcdef");
    assert!(sealed.len() > 16 && sealed != b"0123456789abcdef");
    let unseal = seal_e_tag_fn(crypto::ObjectKey::default());
    assert_eq!(unseal(b"x"), b"x");
}

#[test]
fn a_reader_with_encryption_reports_the_sealed_etag() {
    let mut reader = new_put_obj_reader(hash_reader(b"abc", false));
    let plain = reader.md5_current_hex_string();
    assert_eq!(plain, "d41d8cd98f00b204e9800998ecf8427e");
    reader.with_encryption(hash_reader(b"encrypted", false), &test_key()).unwrap();
    assert_eq!(reader.size(), 9, "the encrypted stream is what is stored");
    let sealed = reader.md5_current_hex_string();
    assert!(sealed.len() > 32 && sealed != plain);

    let mut random = new_put_obj_reader(hash_reader(b"abc", true));
    random.with_encryption(hash_reader(b"encrypted", true), &test_key()).unwrap();
    assert!(random.md5_current_hex_string().ends_with("-1"), "a sealed random etag is cut to 32 characters");

    let mut empty = PutObjReader { reader: None, raw_reader: None, checksum_reader: None, seal_md5_fn: None };
    let error = empty.with_encryption(hash_reader(b"x", false), &test_key()).err().unwrap();
    assert_eq!(error.to_string(), "put-object reader uninitialized");
}

#[test]
fn the_checksum_reader_is_replaced_only_by_a_reader() {
    let mut reader = new_put_obj_reader(hash_reader(b"abc", false));
    let replacement = hash_reader(b"other", false);
    reader.set_checksum_reader(None);
    assert!(Arc::ptr_eq(reader.checksum_reader.as_ref().unwrap(), reader.raw_reader.as_ref().unwrap()));
    reader.set_checksum_reader(Some(replacement.clone()));
    assert!(Arc::ptr_eq(reader.checksum_reader.as_ref().unwrap(), &replacement));
}

#[test]
fn the_checksum_of_a_put_is_none_or_the_server_one() {
    let none = PutObjReader { reader: None, raw_reader: None, checksum_reader: None, seal_md5_fn: None };
    assert_eq!(none.content_checksum_type(), hash::CHECKSUM_NONE);
    assert!(none.content_checksum().is_none());
    assert!(none.raw_server_side_checksum_result().is_none());

    // nothing asked for: no type, no checksum
    let plain = new_put_obj_reader(hash_reader(b"abc", false));
    assert_eq!(plain.content_checksum_type(), hash::CHECKSUM_NONE);
    assert!(plain.content_checksum().is_none());
}

#[test]
fn the_checksum_of_a_put_is_the_server_one_once_the_stream_is_read() {
    // the server computes a CRC32 once the stream is read
    let computed = hash_reader(b"abc", false);
    computed.add_server_side_checksum_hasher(hash::CHECKSUM_CRC32);
    let server = new_put_obj_reader(computed.clone());
    assert_eq!(server.content_checksum_type(), hash::CHECKSUM_CRC32);
    assert!(server.content_checksum().is_none(), "the result exists only after the stream was read");
    assert!(server.raw_server_side_checksum_result().is_none());
    read_to_end(&computed);
    let result = server.content_checksum().unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result["CRC32"], server.raw_server_side_checksum_result().unwrap().encoded);

}

#[test]
fn the_checksum_a_client_sends_takes_precedence_over_the_server_one() {
    // the client sends its own: it takes precedence over the server's
    let supplied = hash_reader(b"abc", false);
    let mut headers = http::HeaderMap::new();
    headers.insert("x-amz-checksum-crc32", "AAAAAA==".parse().unwrap());
    supplied.add_checksum_no_trailer(&headers, false).unwrap();
    supplied.add_server_side_checksum_hasher(hash::CHECKSUM_CRC32);
    let client = new_put_obj_reader(supplied);
    assert_eq!(client.content_checksum_type(), hash::CHECKSUM_CRC32);
    assert_eq!(client.content_checksum().unwrap()["CRC32"], "AAAAAA==");
}
