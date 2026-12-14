use s3lite_msgp as msgp;
use s3lite_types::cmd::{DELETE_TYPE, OBJECT_TYPE, XlMetaV2Object, XlMetaV2Version};
use crate::xl_meta_fixtures_tests::{FIRST_DIR, FIRST_VERSION, SECOND_DIR, meta_of, object, request, version_bytes};

#[test]
fn an_empty_checksum_is_no_checksum() {
    let mut stored = object(FIRST_VERSION, FIRST_DIR, 1_000);
    stored.checksum = Some(Vec::new());
    let meta = meta_of([stored]);
    assert_eq!(meta.to_file_info_for(&request(FIRST_VERSION)).unwrap().checksum, None);
}
