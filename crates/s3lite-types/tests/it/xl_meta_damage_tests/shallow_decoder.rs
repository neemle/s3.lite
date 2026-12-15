use crate::xl_meta_fixtures_tests::{FIRST_DIR, FIRST_VERSION, meta_of, object, request};

#[test]
fn an_empty_checksum_is_no_checksum() {
    let mut stored = object(FIRST_VERSION, FIRST_DIR, 1_000);
    stored.checksum = Some(Vec::new());
    let meta = meta_of([stored]);
    assert_eq!(meta.to_file_info_for(&request(FIRST_VERSION)).unwrap().checksum, None);
}
