use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{Distribution, DriveFormat, DriveId, DrivePosition, LayoutError, PoolKind};
use s3lite_v1_layout::V1Layout;

const SINGLE: &[u8] = include_bytes!("../fixtures/format_single_drive.json");

fn decoded(record: &str) -> Result<DriveFormat, LayoutError> {
    V1Layout::default().decode_format(record.as_bytes())
}

fn with_pool(pool: &str) -> Result<DriveFormat, LayoutError> {
    decoded(&format!(r#"{{"version":"1","format":"xl","xl":{pool}}}"#))
}

fn ids(names: &[&str]) -> Vec<DriveId> {
    names.iter().map(|name| DriveId(name.to_string())).collect()
}

fn format_of(this: &str, sets: &[&[&str]]) -> DriveFormat {
    DriveFormat {
        kind: PoolKind::Erasure,
        deployment: None,
        this: DriveId(this.to_string()),
        sets: sets.iter().map(|set| ids(set)).collect(),
        distribution: None,
    }
}

#[test]
fn the_record_of_a_sample_drive_is_read_and_written_back_byte_for_byte() {
    let layout = V1Layout::default();
    let format = layout.decode_format(SINGLE).expect("a tracked record");
    assert_eq!(format.kind, PoolKind::SingleDrive);
    assert_eq!(format.distribution, Some(Distribution::SipHashParity));
    assert_eq!(format.this, format.sets[0][0]);
    let deployment = format.deployment.as_ref().expect("the record names one");
    assert_eq!(deployment.text, "162b1332-67c9-47bd-bfe4-131e29d708d4");
    assert_eq!(deployment.bytes[..4], [0x16, 0x2b, 0x13, 0x32]);
    assert_eq!(layout.encode_format(&format), Ok(SINGLE.trim_ascii_end().to_vec()));
}

#[test]
fn every_kind_and_distribution_survives_a_round_trip() {
    let layout = V1Layout::default();
    let distributions = [None, Some(Distribution::SipHashParity), Some(Distribution::SipHash), Some(Distribution::Crc32)];
    for kind in [PoolKind::Erasure, PoolKind::SingleDrive] {
        for distribution in distributions {
            let deployment = distribution.map(|_| layout.deployment_id([7; 16]));
            let format = DriveFormat { kind, deployment, distribution, ..format_of("a", &[&["a", "b"]]) };
            let written = layout.encode_format(&format).expect("writable");
            assert_eq!(layout.decode_format(&written), Ok(format));
        }
    }
}

#[test]
fn drive_and_deployment_ids_are_written_as_lower_case_uuids() {
    let layout = V1Layout::default();
    let text = "abababab-abab-abab-abab-abababababab";
    assert_eq!(layout.drive_id([0xab; 16]), DriveId(text.to_string()));
    let deployment = layout.deployment_id([0xab; 16]);
    assert_eq!((deployment.text.as_str(), deployment.bytes), (text, [0xab; 16]));
}

#[test]
fn what_is_not_a_json_object_of_the_right_members_is_corrupt() {
    let corrupt = Err(LayoutError::CorruptedFormat("not a format record"));
    let records = ["", "[]", "1", r#"["1","xl"]"#, r#"{"format":"xl"}"#, r#"{"version":"1","format":null}"#];
    for record in records {
        assert_eq!(decoded(record), corrupt, "{record}");
    }
    assert_eq!(with_pool(r#"{"sets":{}}"#), corrupt);
    assert_eq!(with_pool(r#"{"this":7}"#), corrupt);
    // the pool may be written as an array of its members; one without members names no layout version
    assert_eq!(with_pool("[]"), Err(LayoutError::UnknownFormat));
}

#[test]
fn an_older_layout_is_told_apart_from_an_unknown_one() {
    for older in ["1", "2"] {
        assert_eq!(with_pool(&format!(r#"{{"version":"{older}"}}"#)), Err(LayoutError::OlderFormat));
    }
    assert_eq!(with_pool(r#"{"version":"4"}"#), Err(LayoutError::UnknownFormat));
    let without_pool = decoded(r#"{"version":"1","format":"xl"}"#);
    assert_eq!(without_pool, Err(LayoutError::UnknownFormat));
    let wrapper = decoded(r#"{"version":"2","format":"xl","xl":{"version":"3"}}"#);
    assert_eq!(wrapper, Err(LayoutError::UnknownFormat));
}

#[test]
fn an_unknown_kind_is_named_and_an_unknown_id_or_distribution_is_read_as_it_is() {
    let kind = decoded(r#"{"version":"1","format":"fs","xl":{"version":"3"}}"#);
    assert_eq!(kind, Err(LayoutError::CorruptedFormat("format")));
    // an id that is no UUID is kept with all-zero bytes
    let id = decoded(r#"{"version":"1","format":"xl","id":"nonsense","xl":{"version":"3"}}"#).unwrap();
    let deployment = id.deployment.expect("the record names one");
    assert_eq!((deployment.text.as_str(), deployment.bytes), ("nonsense", [0; 16]));
    // an unknown distribution names none
    let distribution = with_pool(r#"{"version":"3","distributionAlgo":"MOD"}"#).unwrap();
    assert_eq!(distribution.distribution, None);
}

#[test]
fn a_drive_stands_where_its_id_is_first_found() {
    let layout = V1Layout::default();
    let format = format_of("d", &[&["a", "b"], &["c", "d"]]);
    assert_eq!(layout.position(&format), Ok(DrivePosition { set: 1, drive: 1 }));
}

#[test]
fn a_drive_without_a_place_in_its_pool_is_inconsistent() {
    let layout = V1Layout::default();
    let offline = DriveId::OFFLINE;
    let cases = [
        format_of("", &[&[""]]),
        format_of(offline, &[&[offline]]),
        format_of("a", &[]),
        format_of("z", &[&["a", "b"]]),
        format_of("c", &[&["a"], &["b", "c"]]),
    ];
    for format in cases {
        assert_eq!(layout.position(&format), Err(LayoutError::InconsistentDrive), "{format:?}");
    }
}
