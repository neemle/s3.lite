use s3lite_kernel::domain::kernel::ids::short_uuid;

/// The documented base57 alphabet: digits and letters without the look-alike ones.
const ALPHABET: &[u8; 57] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

#[test]
fn fresh_ids_are_distinct_and_in_alphabet() {
    let (first, second) = (short_uuid(), short_uuid());
    assert_ne!(first, second);
    assert_eq!((first.len(), second.len()), (22, 22));
    assert!(first.bytes().all(|character| ALPHABET.contains(&character)));
}
