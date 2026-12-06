use super::{CompleteUpload, CompletionChecksum, PartTotals, StoredUpload, UploadEncryption};
use crate::internal::hash;
use crate::prelude::HashMap;
use crate::{
    CompletePart, ErasureObjects, FileInfo, InvalidArgument, InvalidPart, MULTIPART_META_BUCKET, MULTIPART_META_OBJECT,
    MultipartChecksumError, ObjectLayerDeps, ObjectOptions, ObjectPartInfo, PartTooSmall,
    REPLICATION_SSEC_CHECKSUM_HEADER, RESERVED_METADATA_PREFIX, new_file_info, new_ns_lock,
};
use s3lite_ports::ports::object::UploadRef;
use s3lite_time::Timestamp;
use std::sync::Arc;

const SHA_ABC: &str = "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=";
const SHA_DEF: &str = "y4N5rCCYqhZQKeOTilHaC87PwAj9Z5X0AReGR/lsWzQ=";
const SHA_COMPOSITE: &str = "nATTAFe3VK8bLS1PVnV4LdYaWmWcNO5sKvR1JrZsr6Y=";
const CRC_FIRST: &str = "m+Pgow==";
const CRC_LAST: &str = "Ex2gcA==";
const CRC_FULL: &str = "y/Q5Jg==";
const TAG_FIRST: &str = "900150983cd24fb0d6963f7d28e17f72";
const TAG_LAST: &str = "4ed9407630eb1000c0f6b63842defa7d";

fn upload_metadata(algorithm: &str, mode: &str) -> FileInfo {
    FileInfo {
        name: "report".into(),
        metadata: HashMap::from([
            (hash::SRV_MULTIPART_CHECKSUM.get().to_owned(), algorithm.to_owned()),
            (hash::SRV_MULTIPART_CHECKSUM_TYPE.get().to_owned(), mode.to_owned()),
        ]),
        ..Default::default()
    }
}

fn stored_part(number: usize, size: i64, algorithm: &str, digest: &str) -> ObjectPartInfo {
    ObjectPartInfo {
        number,
        size,
        actual_size: size,
        checksums: Some(HashMap::from([(algorithm.to_owned(), digest.to_owned())])),
        ..Default::default()
    }
}

#[test]
fn composite_completion_keeps_the_digest_and_the_part_count() {
    let stored = upload_metadata("SHA256", "COMPOSITE");
    let options = ObjectOptions {
        want_checksum_type: "COMPOSITE".into(),
        want_checksum: hash::new_checksum_string("SHA256", &format!("{SHA_COMPOSITE}-2")),
        ..Default::default()
    };
    assert!(options.want_checksum.is_some());
    let mut checksum = CompletionChecksum::start("photos", &stored, &options).unwrap();
    for (number, digest) in [(1, SHA_ABC), (2, SHA_DEF)] {
        checksum
            .check_part(
                &CompletePart {
                    part_number: number,
                    checksum_sha256: digest.into(),
                    ..Default::default()
                },
                &stored_part(number as usize, 3, "SHA256", digest),
            )
            .unwrap();
    }
    checksum.verify_wanted(&options, 2).unwrap();
    let mismatch = checksum.verify_wanted(&options, 1).unwrap_err();
    assert!(s3lite_errkit::has(
        &mismatch,
        &MultipartChecksumError::CompleteMultipartChecksumMismatch
    ));

    let bytes = checksum.object_checksum(&options).unwrap();
    let decoded = hash::checksum_from_bytes(&bytes).unwrap();
    assert_eq!(decoded.encoded, SHA_COMPOSITE);
    assert_eq!(decoded.want_parts, 2);
    for (number, digest) in [(1, SHA_ABC), (2, SHA_DEF)] {
        let (part, _) = hash::read_check_sums(&bytes, number);
        assert_eq!(part.unwrap()["SHA256"], digest);
    }
}

#[test]
fn full_object_completion_combines_crc_using_part_lengths_without_client_part_checksums() {
    let stored = upload_metadata("CRC32", "FULL_OBJECT");
    let options = ObjectOptions {
        want_checksum_type: "FULL_OBJECT".into(),
        want_checksum: hash::new_checksum_string("CRC32", CRC_FULL),
        ..Default::default()
    };
    assert!(options.want_checksum.is_some());
    let mut checksum = CompletionChecksum::start("photos", &stored, &options).unwrap();
    for (number, size, digest) in [(1, 4, CRC_FIRST), (2, 5, CRC_LAST)] {
        checksum
            .check_part(
                &CompletePart {
                    part_number: number,
                    ..Default::default()
                },
                &stored_part(number as usize, size, "CRC32", digest),
            )
            .unwrap();
    }
    checksum.verify_wanted(&options, 2).unwrap();
    let wrong = ObjectOptions {
        want_checksum: hash::new_checksum_string("CRC32", CRC_FIRST),
        ..options.clone()
    };
    let mismatch = checksum.verify_wanted(&wrong, 2).unwrap_err();
    assert!(s3lite_errkit::has(
        &mismatch,
        &MultipartChecksumError::CompleteMultipartChecksumMismatch
    ));
    let bytes = checksum.object_checksum(&options).unwrap();
    let decoded = hash::checksum_from_bytes(&bytes).unwrap();
    assert_eq!(decoded.encoded, CRC_FULL);
    assert_eq!(decoded.type_.obj_type(), "FULL_OBJECT");

    let wrapped = ObjectOptions {
        encrypt_fn: Some(Arc::new(|key, bytes| {
            assert_eq!(key, "object-checksum");
            [b"wrapped:".as_slice(), bytes].concat()
        })),
        ..options
    };
    assert_eq!(
        checksum.object_checksum(&wrapped).unwrap(),
        [b"wrapped:".as_slice(), &bytes].concat()
    );
}

#[test]
fn unchecksummed_completion_requires_no_part_checksum_and_writes_no_object_checksum() {
    let options = ObjectOptions::default();
    let mut checksum = CompletionChecksum::start("photos", &FileInfo::default(), &options).unwrap();
    checksum
        .check_part(
            &CompletePart {
                part_number: 1,
                ..Default::default()
            },
            &ObjectPartInfo::default(),
        )
        .unwrap();
    checksum.verify_wanted(&options, 1).unwrap();
    assert!(checksum.object_checksum(&options).is_none());
}

#[test]
fn completion_refuses_conflicting_checksum_algorithm_or_mode() {
    let stored = upload_metadata("SHA256", "COMPOSITE");
    let options = ObjectOptions {
        want_checksum: hash::new_checksum_string("CRC32", CRC_FIRST),
        ..Default::default()
    };
    let error = CompletionChecksum::start("photos", &stored, &options).err().unwrap();
    let invalid = error.downcast_ref::<InvalidArgument>().unwrap();
    assert_eq!((invalid.bucket.as_str(), invalid.object.as_str()), ("photos", "report"));
    assert!(
        invalid
            .err
            .as_ref()
            .unwrap()
            .to_string()
            .contains("checksum algorithm mismatch")
    );

    let options = ObjectOptions {
        want_checksum_type: "FULL_OBJECT".into(),
        ..Default::default()
    };
    let error = CompletionChecksum::start("photos", &stored, &options).err().unwrap();
    assert!(s3lite_errkit::has(
        &error,
        &MultipartChecksumError::CompleteMultipartChecksumTypeMismatch
    ));
    assert!(error.to_string().contains("FULL_OBJECT"));
    assert!(error.to_string().contains("COMPOSITE"));
}

#[test]
fn composite_completion_reports_missing_mismatched_and_unreadable_part_checksums() {
    let mut checksum = CompletionChecksum::start(
        "photos",
        &upload_metadata("SHA256", "COMPOSITE"),
        &ObjectOptions::default(),
    )
    .unwrap();
    let expected = stored_part(7, 3, "SHA256", SHA_ABC);
    let part = CompletePart {
        part_number: 7,
        ..Default::default()
    };
    let error = checksum.check_part(&part, &expected).unwrap_err();
    assert!(s3lite_errkit::has(&error, &MultipartChecksumError::MissingPartChecksum));
    assert!(error.to_string().contains("part 7"));

    let mismatched = CompletePart {
        checksum_sha256: SHA_DEF.into(),
        ..part.clone()
    };
    let error = checksum.check_part(&mismatched, &expected).unwrap_err();
    let invalid = error.downcast_ref::<InvalidPart>().unwrap();
    assert_eq!(
        (
            invalid.part_number,
            invalid.exp_e_tag.as_str(),
            invalid.got_e_tag.as_str()
        ),
        (7, SHA_ABC, SHA_DEF)
    );

    let unreadable = CompletePart {
        checksum_sha256: "unavailable".into(),
        ..part.clone()
    };
    for (request, stored) in [
        (&part, ObjectPartInfo::default()),
        (&unreadable, stored_part(7, 3, "SHA256", "unavailable")),
    ] {
        let error = checksum.check_part(request, &stored).unwrap_err();
        assert_eq!(error.downcast_ref::<InvalidPart>().unwrap().part_number, 7);
    }
    assert!(checksum.combined.is_empty(), "refused parts do not enter the checksum");
}

fn memory_set() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| panic!("completion planning must not access a drive")),
        get_lockers: Arc::new(|| panic!("completion planning must not acquire locks")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

#[path = "completion_sealing_tests.rs"]
mod completion_sealing;
#[path = "completion_encryption_tests.rs"]
mod completion_encryption;
