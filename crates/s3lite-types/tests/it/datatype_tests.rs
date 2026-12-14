//! The JSON form of the object layer data types and the byte buffer pool of the storage format code.
use s3lite_types::cmd::byte_pool::{BIGGER_BUF_MIN, DEFAULT_BUFFER_SIZE, MAX_BUFFER_SIZE, MIN_BUFFER_SIZE, get_byte_buffer, put_byte_buffer};
use s3lite_types::cmd::{BucketInfo, ObjectInfo};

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
