use super::*;
use crate::bucket_meta_types::constants::{BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION};

fn header(format: u16, version: u16) -> Vec<u8> {
    [format.to_le_bytes(), version.to_le_bytes()].concat()
}

#[test]
fn stored_metadata_requires_a_payload_and_a_supported_header() {
    let mut metadata = BucketMetadata { name: "prior".into(), ..Default::default() };
    let unsupported_format = BUCKET_METADATA_FORMAT + 1;
    let unsupported_version = BUCKET_METADATA_VERSION + 1;
    let cases = [
        (header(BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION), "loadBucketMetadata: no data".to_owned()),
        ({
            let mut bytes = header(unsupported_format, unsupported_version);
            bytes.push(0x80);
            bytes
        }, format!("loadBucketMetadata: unknown format: {unsupported_format}")),
        ({
            let mut bytes = header(BUCKET_METADATA_FORMAT, unsupported_version);
            bytes.push(0x80);
            bytes
        }, format!("loadBucketMetadata: unknown version: {unsupported_version}")),
    ];
    for (bytes, expected) in cases {
        assert_eq!(metadata.decode_file(&bytes).unwrap_err().to_string(), expected);
        assert_eq!(metadata.name, "prior");
    }
}

#[test]
fn supported_stored_metadata_decodes_the_messagepack_document() {
    let revision = Timestamp::from_secs_nanos(1_700_000_001, 500_000_000);
    let source = BucketMetadata {
        name: "reports".into(),
        created: Timestamp::from_secs_nanos(1_700_000_000, 0),
        quota_config_json: br#"{"size":1024,"quotatype":"hard"}"#.to_vec(),
        quota_config_updated_at: revision,
        ..Default::default()
    };
    let mut decoded = BucketMetadata::default();
    let mut wrong_document = header(BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION);
    wrong_document.push(0x90);
    assert!(decoded.decode_file(&wrong_document).is_err(), "the payload must be a metadata map");

    let bytes = source.marshal_msg(header(BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION)).unwrap();
    decoded.decode_file(&bytes).unwrap();
    assert_eq!(decoded.name, "reports");
    assert_eq!(decoded.created, source.created);
    assert_eq!(decoded.quota_config_json, source.quota_config_json);
    assert_eq!(decoded.last_update(), revision);
    assert!(decoded.quota_config.is_none());
}
