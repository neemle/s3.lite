use super::read_part::scan_part_number;
use super::upload_metadata::{complete_upload_metadata, new_upload_file_info, take_replicated_checksum};
use super::{extract_mod_time_from_upload_id_dir, multipart_upload_info, obj_part_to_part_err, part_info_of};
use crate::internal::{hash, http as xhttp};
use crate::{ErasureError, InvalidPart, ObjectOptions, ObjectPartInfo, REPLICATION_SSEC_CHECKSUM_HEADER};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use s3lite_time::Timestamp;
use std::collections::HashMap;

const UPLOAD_DIR: &str = "b741eec9-f331-4af9-9869-83d4953d81eax1700000000000000000";

#[test]
fn current_and_legacy_upload_directories_preserve_their_initiation_time() {
    let deps = crate::ObjectLayerDeps::standalone();
    let layout = deps.layout.clone();
    let initiated = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let encoded_legacy = URL_SAFE_NO_PAD.encode(UPLOAD_DIR.as_bytes());
    assert_eq!(extract_mod_time_from_upload_id_dir(layout.as_ref(), UPLOAD_DIR), initiated);
    assert_eq!(extract_mod_time_from_upload_id_dir(layout.as_ref(), &encoded_legacy), initiated);
    assert_eq!(extract_mod_time_from_upload_id_dir(layout.as_ref(), "legacy-upload"), Timestamp::default());
    assert_eq!(extract_mod_time_from_upload_id_dir(layout.as_ref(), "old-format!"), Timestamp::default());
    let unknown_time = URL_SAFE_NO_PAD.encode("legacy-uuidxmissing-time");
    assert_eq!(extract_mod_time_from_upload_id_dir(layout.as_ref(), &unknown_time), Timestamp::default());
    let old_uuid = URL_SAFE_NO_PAD.encode("b741eec9-f331-4af9-9869-83d4953d81ea");
    assert_eq!(extract_mod_time_from_upload_id_dir(layout.as_ref(), &old_uuid), Timestamp::default());

    let upload = multipart_upload_info(&deps, "photos", "image.jpg", UPLOAD_DIR, Timestamp::default());
    assert_eq!((upload.bucket.as_str(), upload.object.as_str()), ("photos", "image.jpg"));
    assert_eq!(upload.initiated, initiated);
    assert_eq!(URL_SAFE_NO_PAD.decode(upload.upload_id).unwrap(), format!("{}.{UPLOAD_DIR}", deps.node.deployment_id()).as_bytes());

    let legacy = multipart_upload_info(&deps, "photos", "image.jpg", "legacy-upload", initiated);
    assert_eq!(legacy.initiated, initiated);
}

#[test]
fn part_filenames_and_metadata_preserve_only_the_reported_fields() {
    assert_eq!(scan_part_number("part.7"), Some(7));
    assert_eq!(scan_part_number("part.7.meta"), Some(7));
    assert_eq!(scan_part_number("xl.meta"), None);
    let started = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let mut part = ObjectPartInfo { number: 7, size: 1024, actual_size: 992, mod_time: started, ..Default::default() };
    assert!(part_info_of(&part).checksum_crc32.is_empty());
    part.checksums = Some(HashMap::from([("CRC32".into(), "m+Pgow==".into())]));
    let info = part_info_of(&part);
    assert_eq!((info.part_number, info.size, info.actual_size, info.last_modified), (7, 1024, 992, started));
    assert_eq!(info.checksum_crc32, "m+Pgow==");
    assert!(info.checksum_sha256.is_empty());
}

#[test]
fn stored_part_failures_distinguish_absence_from_quorum_and_other_errors() {
    let mut part = ObjectPartInfo { number: 7, ..Default::default() };
    for missing in ["file not found", "Specified part could not be found"] {
        part.error = missing.into();
        assert_eq!(obj_part_to_part_err(&part).downcast_ref::<InvalidPart>().unwrap().part_number, 7);
    }
    part.error = ErasureError::ReadQuorum.to_string();
    assert!(s3lite_errkit::has(&obj_part_to_part_err(&part), &ErasureError::ReadQuorum));
    part.error = "drive returned an unrecognized part error".into();
    assert_eq!(obj_part_to_part_err(&part).to_string(), part.error);
}

#[test]
fn new_upload_metadata_consumes_replicated_checksum_and_records_public_headers() {
    let options = ObjectOptions {
        versioned: true,
        version_id: "c6a4733a-8993-4a17-b835-ddd8cb6dc52b".into(),
        want_checksum: hash::new_checksum_string("CRC32", "m+Pgow=="),
        ..Default::default()
    };
    let mut metadata = HashMap::from([
        (REPLICATION_SSEC_CHECKSUM_HEADER.into(), "YWJj".into()),
        (xhttp::AMZ_STORAGE_CLASS.into(), "STANDARD".into()),
    ]);
    let info = new_upload_file_info("photos", "image.jpg", &options, (2, 2), &mut metadata);
    assert_eq!(info.version_id, options.version_id);
    assert!(uuid::Uuid::parse_str(&info.data_dir).is_ok());
    assert_eq!(info.checksum.as_deref(), Some(b"abc".as_slice()));
    assert!(!metadata.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER));

    complete_upload_metadata("image.jpg", &options, &mut metadata);
    assert_eq!(metadata["content-type"], "image/jpeg");
    assert_eq!(metadata[hash::SRV_MULTIPART_CHECKSUM.get()], "CRC32");
    assert!(!metadata.contains_key(xhttp::AMZ_STORAGE_CLASS));
}

#[test]
fn malformed_replicated_checksum_is_consumed_without_overwriting_custom_metadata() {
    let mut metadata = HashMap::from([
        (REPLICATION_SSEC_CHECKSUM_HEADER.into(), "bad*encoding".into()),
        ("content-type".into(), "application/octet-stream".into()),
        (xhttp::AMZ_STORAGE_CLASS.into(), "REDUCED_REDUNDANCY".into()),
    ]);
    assert!(take_replicated_checksum(&mut metadata).is_none());
    assert!(!metadata.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER));

    complete_upload_metadata("image.jpg", &ObjectOptions::default(), &mut metadata);
    assert_eq!(metadata["content-type"], "application/octet-stream");
    assert_eq!(metadata[xhttp::AMZ_STORAGE_CLASS], "REDUCED_REDUNDANCY");
    assert!(!metadata.contains_key(hash::SRV_MULTIPART_CHECKSUM.get()));
}

#[test]
fn an_unset_checksum_does_not_mark_an_upload_as_checksummed() {
    let options = ObjectOptions { want_checksum: Some(hash::Checksum::default()), ..Default::default() };
    let mut metadata = HashMap::new();
    complete_upload_metadata("image.jpg", &options, &mut metadata);
    assert!(!metadata.contains_key(hash::SRV_MULTIPART_CHECKSUM.get()));
    assert!(!metadata.contains_key(hash::SRV_MULTIPART_CHECKSUM_TYPE.get()));
}
