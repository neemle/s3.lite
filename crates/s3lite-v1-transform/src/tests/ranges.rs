use super::support::{entries, transform, version};
use s3lite_ports::ports::transform::EncryptionFormat;
use s3lite_stored_model::{
    EncryptionRecord, ObjectVersion, ReadPlan, SealAlgorithm, SealedKey, SseKind, TransformError,
};

/// Stored size of 70000 client bytes: one full and one short package.
const PART: u64 = 70_064;

fn plan(first_part: usize, stored_offset: u64, stored_length: u64, sequence: u32, skip: u64) -> ReadPlan {
    ReadPlan {
        first_part,
        stored_offset,
        stored_length,
        sequence,
        skip_stream: skip,
        skip_content: 0,
    }
}

fn with_parts(stored_sizes: Vec<i64>, etag: Option<&str>) -> ObjectVersion {
    let mut held = version();
    held.parts.stored_sizes = stored_sizes;
    held.user = etag.map(|etag| entries(&[("content-type", "x"), ("etag", etag)]));
    held
}

fn record(multipart: bool) -> EncryptionRecord {
    EncryptionRecord {
        kind: SseKind::Managed,
        key: SealedKey {
            algorithm: SealAlgorithm::DareHmacSha256,
            iv: [0; 32],
            sealed: [0; 64],
        },
        data_key: None,
        context: None,
        multipart,
    }
}

#[test]
fn stored_and_client_sizes_follow_the_package_formulas() {
    let cases = [
        (0, 0),
        (1, 33),
        (65_535, 65_567),
        (65_536, 65_568),
        (65_537, 65_601),
        (70_000, PART),
    ];
    for (plain, stored) in cases {
        assert_eq!(transform().encrypted_size(plain), Ok(stored));
        assert_eq!(transform().decrypted_size(stored), Ok(plain));
    }
}

#[test]
fn a_size_no_stream_has_is_refused() {
    for stored in [1, 32, 65_568 + 32] {
        let size = transform().decrypted_size(stored);
        assert_eq!(size, Err(TransformError::Damaged("encrypted size")));
    }
    let size = transform().encrypted_size((1 << 48) + 1);
    assert_eq!(size, Err(TransformError::Invalid("plaintext size")));
}

#[test]
fn a_multipart_object_has_the_marker_valid_sizes_and_no_single_etag() {
    let sizes = vec![70_064, 33];
    let joined = Some("0123456789abcdef0123456789abcdef-2");
    assert!(transform().is_multipart(&record(true), &with_parts(sizes.clone(), joined)));
    assert!(transform().is_multipart(&record(true), &with_parts(sizes.clone(), None)));
    assert!(!transform().is_multipart(&record(false), &with_parts(sizes.clone(), joined)));
    let single = Some("0123456789abcdef0123456789abcdef");
    assert!(!transform().is_multipart(&record(true), &with_parts(sizes, single)));
    assert!(!transform().is_multipart(&record(true), &with_parts(vec![5], joined)));
    assert!(!transform().is_multipart(&record(true), &with_parts(vec![-1], joined)));
}

#[test]
fn the_older_name_of_the_etag_entry_marks_a_single_object_too() {
    let single = "0123456789abcdef0123456789abcdef";
    let mut held = with_parts(vec![33], None);
    held.user = Some(entries(&[("md5Sum", single)]));
    assert!(!transform().is_multipart(&record(true), &held));
    held.user = Some(entries(&[
        ("md5Sum", single),
        ("etag", "0123456789abcdef0123456789abcdef-1"),
    ]));
    assert!(transform().is_multipart(&record(true), &held));
}

#[test]
fn a_read_starts_at_the_package_of_its_first_byte_and_ends_with_that_of_its_last() {
    let stored = [transform().encrypted_size(200_000).expect("size")];
    let cases = [
        (0..1, plan(0, 0, 65_568, 0, 0)),
        (65_541..65_551, plan(0, 65_568, 65_568, 1, 5)),
        (65_535..65_537, plan(0, 0, 131_136, 0, 65_535)),
        (199_999..200_000, plan(0, 196_704, stored[0] - 196_704, 3, 3_391)),
    ];
    for (wanted, expected) in cases {
        assert_eq!(
            transform().plan_encrypted_read(&stored, wanted.clone()),
            Ok(expected),
            "{wanted:?}"
        );
    }
}

#[test]
fn a_read_over_parts_counts_the_stored_bytes_of_the_parts_before() {
    let stored = [PART, PART];
    let across = transform().plan_encrypted_read(&stored, 69_999..70_001);
    assert_eq!(across, Ok(plan(0, 65_568, PART, 1, 4_463)));
    let second = transform().plan_encrypted_read(&stored, 70_003..70_004);
    assert_eq!(second, Ok(plan(1, PART, 65_568, 0, 3)));
}

#[test]
fn an_empty_part_holds_no_byte() {
    let read = transform().plan_encrypted_read(&[0, 33], 0..1);
    assert_eq!(read, Ok(plan(1, 0, 33, 0, 0)));
}

#[test]
fn a_range_outside_the_object_is_refused() {
    for (start, end) in [(0, 0), (5, 3), (0, 70_001), (70_000, 70_001)] {
        let read = transform().plan_encrypted_read(&[PART], start..end);
        assert_eq!(read, Err(TransformError::OutOfRange));
    }
}

#[test]
fn an_empty_object_takes_the_empty_range() {
    let sizes: [&[u64]; 2] = [&[], &[0]];
    for stored in sizes {
        let read = transform().plan_encrypted_read(stored, 0..0);
        assert_eq!(read, Ok(plan(0, 0, 0, 0, 0)));
        let past = transform().plan_encrypted_read(stored, 0..1);
        assert_eq!(past, Err(TransformError::OutOfRange));
    }
}

#[test]
fn a_part_of_an_impossible_size_is_damaged() {
    let read = transform().plan_encrypted_read(&[PART, 7], 0..1);
    assert_eq!(read, Err(TransformError::Damaged("encrypted size")));
}

#[test]
fn part_sizes_that_overflow_are_damaged() {
    let huge = transform().encrypted_size(1 << 48).expect("size");
    let parts = vec![huge; 70_000];
    let read = transform().plan_encrypted_read(&parts, 0..1);
    assert_eq!(read, Err(TransformError::Damaged("encrypted size")));
}
