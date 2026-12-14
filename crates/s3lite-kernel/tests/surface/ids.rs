use s3lite_kernel::domain::kernel::ids::{short_uuid};

#[test]
fn fresh_ids_are_distinct_and_in_alphabet() {
    let (first, second) = (short_uuid(), short_uuid());
    assert_ne!(first, second);
    assert!(first.bytes().all(|character| ALPHABET.contains(&character)));
}
