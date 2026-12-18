//! Node 1 part 4: the drive format record.

use super::spelled;
use super::support::{bytes, drive, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{Distribution, DriveFormat, DriveId, DrivePosition, LayoutError};

const FIRST: &str = "9fda9dc5-898a-4bc9-af3d-72f3128280b5";
const SECOND: &str = "f182e48f-447a-42a0-b661-c6d579248e7c";
const THIRD: &str = "211e383e-c8df-49b5-9a25-415539c94ed7";
const FOURTH: &str = "00e999b5-6a3c-4d21-84b0-28b79b638feb";
const DEPLOYMENT: &str = "ec71db4e-b81d-4b28-b8b6-3882b0ba8a88";

const SINGLE: &[u8] = include_bytes!("../../tests/fixtures/format_single_drive.json");
const FOUR_FIRST: &[u8] = include_bytes!("../../tests/fixtures/format_four_drive_1.json");
const FOUR_THIRD: &[u8] = include_bytes!("../../tests/fixtures/format_four_drive_3.json");
const TWELVE_SEVENTH: &[u8] = include_bytes!("../../tests/fixtures/format_twelve_drive_7.json");

fn four(this: &str) -> DriveFormat {
    DriveFormat {
        version: "1".to_string(),
        backend: "xl".to_string(),
        deployment: DEPLOYMENT.to_string(),
        layout_version: "3".to_string(),
        this: drive(this),
        sets: vec![[FIRST, SECOND, THIRD, FOURTH].map(drive).to_vec()],
        distribution: Distribution::SipHashParity.name().to_string(),
    }
}

#[test]
fn the_stored_records_of_sample_drives_are_read() {
    let format = layout(spelled("{v}"));
    assert_eq!(format.decode_format(FOUR_FIRST).unwrap(), four(FIRST));
    assert_eq!(format.decode_format(FOUR_THIRD).unwrap(), four(THIRD));
    let single = format.decode_format(SINGLE).unwrap();
    assert_eq!(single.sets, vec![vec![drive("5f477be4-eeea-4955-887f-64a31c7084ff")]]);
}

#[test]
fn the_stored_records_of_sample_drives_are_written_back_byte_for_byte() {
    let format = layout(spelled("{v}"));
    for record in [SINGLE, FOUR_FIRST, FOUR_THIRD, TWELVE_SEVENTH] {
        let read = format.decode_format(record).unwrap();
        assert_eq!(format.encode_format(&read), record);
    }
}

#[test]
fn a_drive_stands_where_its_identity_first_occurs() {
    let format = layout(spelled("{v}"));
    for (record, place) in [(SINGLE, (0, 0)), (FOUR_THIRD, (0, 2)), (TWELVE_SEVENTH, (0, 6))] {
        let read = format.decode_format(record).unwrap();
        let wanted = DrivePosition {
            set: place.0,
            drive: place.1,
        };
        assert_eq!(format.position(&read), Ok(wanted));
    }
    let mut two_sets = four(FIRST);
    two_sets.sets.push(["a", "b", "c", "d"].map(drive).to_vec());
    two_sets.this = drive("c");
    assert_eq!(format.position(&two_sets), Ok(DrivePosition { set: 1, drive: 2 }));
    two_sets.sets[1][0] = drive("c");
    two_sets.sets[1][3] = drive(FIRST);
    assert_eq!(format.position(&two_sets), Ok(DrivePosition { set: 1, drive: 0 }));
    two_sets.this = drive(FIRST);
    assert_eq!(format.position(&two_sets), Ok(DrivePosition { set: 0, drive: 0 }));
}

#[test]
fn only_as_many_entries_of_a_set_as_the_first_set_has_are_looked_at() {
    let format = layout("");
    let mut record = four("e");
    record.sets = vec![["a", "b"].map(drive).to_vec(), ["c", "d", "e"].map(drive).to_vec()];
    assert_eq!(format.position(&record), Err(LayoutError::UnlistedDrive));
    record.this = drive("d");
    assert_eq!(format.position(&record), Ok(DrivePosition { set: 1, drive: 1 }));
    record.sets[1] = vec![drive("c")];
    record.this = drive("c");
    assert_eq!(format.position(&record), Ok(DrivePosition { set: 1, drive: 0 }));
}

#[test]
fn a_drive_without_a_position_is_refused_with_the_reason() {
    let format = layout("");
    let absent = DriveFormat {
        this: drive("9FDA9DC5-898A-4BC9-AF3D-72F3128280B5"),
        ..four(FIRST)
    };
    let mut offline = four(FIRST);
    offline.sets[0][1] = drive(DriveId::OFFLINE);
    offline.this = drive(DriveId::OFFLINE);
    let mut unnamed = four(FIRST);
    unnamed.sets[0][1] = drive("");
    unnamed.this = drive("");
    let no_sets = DriveFormat {
        sets: vec![],
        ..four(FIRST)
    };
    let mut empty_first = four(FIRST);
    empty_first.sets.insert(0, vec![]);
    for (record, refused) in [
        (absent, LayoutError::UnlistedDrive),
        (offline, LayoutError::OfflineDrive),
        (unnamed, LayoutError::NoDriveIdentity),
        (no_sets, LayoutError::UnlistedDrive),
        (empty_first, LayoutError::UnlistedDrive),
    ] {
        assert_eq!(format.position(&record), Err(refused));
    }
}

#[test]
fn offline_slots_are_kept_as_written() {
    let format = layout("");
    let mut record = four(FIRST);
    record.sets[0][2] = drive(DriveId::OFFLINE);
    record.sets[0][3] = drive(DriveId::OFFLINE);
    let written = format.encode_format(&record);
    assert_eq!(format.decode_format(&written), Ok(record));
}

#[test]
fn a_new_identity_is_written_lower_case_and_hyphenated() {
    let format = layout("");
    assert_eq!(format.drive_id(bytes(FIRST)), drive(FIRST));
    let deployment = format.deployment_id(bytes(DEPLOYMENT));
    assert_eq!(deployment.text, DEPLOYMENT);
    assert_eq!(deployment.bytes, bytes(DEPLOYMENT));
}

#[test]
fn every_distribution_is_read_and_written_by_its_name() {
    let format = layout("");
    for name in ["SIPMOD+PARITY", "SIPMOD", "CRCMOD", "XXHASH", ""] {
        let record = DriveFormat {
            distribution: name.to_string(),
            ..four(FIRST)
        };
        let written = format.encode_format(&record);
        let text = String::from_utf8(written.clone()).unwrap();
        assert!(
            text.ends_with(&format!("\"distributionAlgo\":\"{name}\"}}}}")),
            "{text}"
        );
        assert_eq!(format.decode_format(&written), Ok(record));
    }
}

#[test]
fn a_converted_record_has_an_empty_deployment() {
    let format = layout("");
    let record = DriveFormat {
        deployment: String::new(),
        ..four(FIRST)
    };
    let written = format.encode_format(&record);
    assert!(String::from_utf8(written.clone()).unwrap().contains("\"id\":\"\","));
    assert_eq!(format.decode_format(&written), Ok(record));
}

#[test]
fn a_record_is_written_as_it_is_whatever_its_shape() {
    let format = layout("");
    let lone = vec![drive("a")];
    let uneven = vec![["a", "b"].map(drive).to_vec(), lone.clone()];
    for (backend, sets) in [
        ("xl", vec![lone.clone(), lone.clone()]),
        ("xl-single", uneven),
        ("xl", vec![]),
    ] {
        let record = DriveFormat {
            backend: backend.to_string(),
            sets,
            ..four(FIRST)
        };
        let written = format.encode_format(&record);
        assert_eq!(format.decode_format(&written), Ok(record));
    }
}
