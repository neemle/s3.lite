//! The JSON form of the object layer data types and the byte buffer pool of the storage format code.
use crate::cmd::byte_pool::{
    BIGGER_BUF_MIN, DEFAULT_BUFFER_SIZE, MAX_BUFFER_SIZE, MIN_BUFFER_SIZE, get_byte_buffer,
    get_byte_buffer_cap, put_byte_buffer,
};
use crate::cmd::object_api_datatypes::{BucketInfo, ObjectInfo};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

#[test]
fn the_info_of_a_bucket_goes_through_json() {
    let info = BucketInfo { name: "photos".into(), versioning: true, object_locking: true, ..Default::default() };
    let json = serde_json::to_string(&info).unwrap();
    assert!(json.contains("\"Name\":\"photos\"") && json.contains("\"ObjectLocking\":true"), "{json}");
    let back: BucketInfo = serde_json::from_str(&json).unwrap();
    assert_eq!((back.name.as_str(), back.versioning, back.object_locking), ("photos", true, true));
    assert_eq!(back.created, info.created);
}

#[test]
fn the_info_of_an_object_goes_through_json_and_prints_its_identity() {
    let info = ObjectInfo { bucket: "photos".into(), name: "cat.png".into(), size: 5, e_tag: "etag".into(), version_id: "v1".into(), delete_marker: true, ..Default::default() };
    let back: ObjectInfo = serde_json::from_str(&serde_json::to_string(&info).unwrap()).unwrap();
    assert_eq!((back.bucket.as_str(), back.name.as_str(), back.size, back.e_tag.as_str()), ("photos", "cat.png", 5, "etag"));
    assert!(back.delete_marker && back.actual_size.is_none());
    let printed = format!("{info:?}");
    assert!(printed.contains("Name: \"cat.png\"") && printed.contains("VersionID: \"v1\""), "{printed}");
}

#[test]
fn a_buffer_of_every_size_class_is_empty_and_big_enough() {
    for want in [0, 100, DEFAULT_BUFFER_SIZE - 1, DEFAULT_BUFFER_SIZE, 20_000, BIGGER_BUF_MIN, MAX_BUFFER_SIZE, MAX_BUFFER_SIZE + 1] {
        let buffer = get_byte_buffer_cap(want);
        assert!(buffer.is_empty() && buffer.capacity() >= want, "{want}");
        put_byte_buffer(buffer);
    }
}

#[test]
fn a_returned_buffer_is_cleared_when_it_is_taken_again() {
    let mut buffer = get_byte_buffer();
    buffer.extend_from_slice(b"left over");
    put_byte_buffer(buffer);
    assert!(get_byte_buffer().is_empty());
    put_byte_buffer(Vec::with_capacity(BIGGER_BUF_MIN));
    assert!(get_byte_buffer_cap(BIGGER_BUF_MIN).capacity() >= BIGGER_BUF_MIN);
    put_byte_buffer(Vec::with_capacity(MIN_BUFFER_SIZE - 1));
    put_byte_buffer(Vec::with_capacity(MAX_BUFFER_SIZE));
}
