use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DriveFormat, DriveId, DrivePosition, LayoutError};
use s3lite_v1_layout::V1Layout;

const SINGLE: &[u8] = include_bytes!("../fixtures/format_single_drive.json");

fn decoded(record: &str) -> Result<DriveFormat, LayoutError> {
    V1Layout::default().decode_format(record.as_bytes())
}

fn ids(names: &[&str]) -> Vec<DriveId> {
    names.iter().map(|name| DriveId(name.to_string())).collect()
}

fn format_of(this: &str, sets: &[&[&str]]) -> DriveFormat {
    DriveFormat {
        this: DriveId(this.to_string()),
        sets: sets.iter().map(|set| ids(set)).collect(),
        ..DriveFormat::default()
    }
}

#[test]
fn the_record_of_a_sample_drive_is_read_and_written_back_byte_for_byte() {
    let layout = V1Layout::default();
    let format = layout.decode_format(SINGLE).expect("a tracked record");
    assert_eq!((format.version.as_str(), format.backend.as_str()), ("1", "xl-single"));
    assert_eq!((format.layout_version.as_str(), format.distribution.as_str()), ("3", "SIPMOD+PARITY"));
    assert_eq!(format.this, format.sets[0][0]);
    assert_eq!(format.deployment, "162b1332-67c9-47bd-bfe4-131e29d708d4");
    assert_eq!(layout.encode_format(&format), SINGLE.trim_ascii_end().to_vec());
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
fn what_is_not_a_json_object_of_the_right_members_is_unreadable() {
    let records = [
        "",
        "[]",
        "1",
        r#"["1","xl"]"#,
        r#"{"format":null}"#,
        r#"{"xl":{"sets":{}}}"#,
        r#"{"xl":{"this":7}}"#,
    ];
    for record in records {
        assert!(matches!(decoded(record), Err(LayoutError::UnreadableRecord(_))), "{record}");
    }
}

#[test]
fn a_drive_stands_where_its_id_is_first_found() {
    let layout = V1Layout::default();
    let format = format_of("d", &[&["a", "b"], &["c", "d"]]);
    assert_eq!(layout.position(&format), Ok(DrivePosition { set: 1, drive: 1 }));
}

#[test]
fn a_drive_without_a_place_in_its_pool_is_refused() {
    let layout = V1Layout::default();
    let offline = DriveId::OFFLINE;
    let cases = [
        (format_of("", &[&[""]]), LayoutError::NoDriveIdentity),
        (format_of(offline, &[&[offline]]), LayoutError::OfflineDrive),
        (format_of("a", &[]), LayoutError::UnlistedDrive),
        (format_of("z", &[&["a", "b"]]), LayoutError::UnlistedDrive),
        (format_of("c", &[&["a"], &["b", "c"]]), LayoutError::UnlistedDrive),
    ];
    for (format, refused) in cases {
        assert_eq!(layout.position(&format), Err(refused), "{format:?}");
    }
}
