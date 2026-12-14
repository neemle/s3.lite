//! Node 1 part 4: the drive format record.

use super::support::{bytes, drive, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DeploymentId, Distribution, DriveFormat, DriveId, DrivePosition, LayoutError};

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
        deployment: Some(DeploymentId(bytes(DEPLOYMENT))),
        this: drive(this),
        sets: vec![[FIRST, SECOND, THIRD, FOURTH].map(drive).to_vec()],
        distribution: Distribution::SipHashParity,
    }
}

#[test]
fn the_stored_records_of_sample_drives_are_read() {
    let format = layout("minio");
    assert_eq!(format.decode_format(FOUR_FIRST).unwrap(), four(FIRST));
    assert_eq!(format.decode_format(FOUR_THIRD).unwrap(), four(THIRD));
    let single = format.decode_format(SINGLE).unwrap();
    assert_eq!(single.sets, vec![vec![drive("5f477be4-eeea-4955-887f-64a31c7084ff")]]);
}

#[test]
fn the_stored_records_of_sample_drives_are_written_back_byte_for_byte() {
    let format = layout("minio");
    for record in [SINGLE, FOUR_FIRST, FOUR_THIRD, TWELVE_SEVENTH] {
        let read = format.decode_format(record).unwrap();
        assert_eq!(format.encode_format(&read).unwrap(), record);
    }
}

#[test]
fn a_drive_stands_where_its_identity_occurs_in_the_sets() {
    let format = layout("minio");
    for (record, place) in [(SINGLE, (0, 0)), (FOUR_THIRD, (0, 2)), (TWELVE_SEVENTH, (0, 6))] {
        let read = format.decode_format(record).unwrap();
        let wanted = DrivePosition {
            set: place.0,
            drive: place.1,
        };
        assert_eq!(format.position(&read), Ok(wanted));
    }
    let mut two_sets = four(FIRST);
    two_sets.sets.push(vec![
        DriveId([1; 16]),
        DriveId([2; 16]),
        DriveId([3; 16]),
        DriveId([4; 16]),
    ]);
    two_sets.this = DriveId([3; 16]);
    assert_eq!(format.position(&two_sets), Ok(DrivePosition { set: 1, drive: 2 }));
}

#[test]
fn an_identity_without_one_position_is_inconsistent() {
    let format = layout("");
    let mut absent = four(FIRST);
    absent.this = DriveId([7; 16]);
    let mut twice = four(FIRST);
    twice.sets[0][3] = drive(FIRST);
    let mut offline = four(FIRST);
    offline.sets[0][1] = DriveId::OFFLINE;
    offline.this = DriveId::OFFLINE;
    for record in [absent, twice, offline] {
        assert_eq!(format.position(&record), Err(LayoutError::InconsistentDrive));
    }
}

#[test]
fn offline_slots_are_kept_as_written() {
    let format = layout("");
    let mut record = four(FIRST);
    record.sets[0][2] = DriveId::OFFLINE;
    record.sets[0][3] = DriveId::OFFLINE;
    let written = format.encode_format(&record).unwrap();
    assert!(
        String::from_utf8(written.clone())
            .unwrap()
            .contains("ffffffff-ffff-ffff-ffff-ffffffffffff")
    );
    assert_eq!(format.decode_format(&written), Ok(record));
}

#[test]
fn every_distribution_is_read_and_written_by_its_name() {
    let format = layout("");
    for (distribution, name) in [
        (Distribution::SipHashParity, "SIPMOD+PARITY"),
        (Distribution::SipHash, "SIPMOD"),
        (Distribution::Crc32, "CRCMOD"),
    ] {
        let record = DriveFormat {
            distribution,
            ..four(FIRST)
        };
        let written = format.encode_format(&record).unwrap();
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
        deployment: None,
        ..four(FIRST)
    };
    let written = format.encode_format(&record).unwrap();
    assert!(String::from_utf8(written.clone()).unwrap().contains("\"id\":\"\","));
    assert_eq!(format.decode_format(&written), Ok(record));
}

#[test]
fn a_set_has_2_to_16_drives() {
    let format = layout("");
    for size in [2u8, 16] {
        let record = DriveFormat {
            sets: vec![(1..=size).map(|number| DriveId([number; 16])).collect()],
            this: DriveId([1; 16]),
            ..four(FIRST)
        };
        let written = format.encode_format(&record).unwrap();
        assert_eq!(format.decode_format(&written), Ok(record));
    }
}

#[test]
fn a_record_that_breaks_the_set_rules_is_not_written() {
    let format = layout("");
    let lone = vec![DriveId([1; 16])];
    let seventeen = (1..=17u8).map(|number| DriveId([number; 16])).collect();
    let uneven = vec![vec![DriveId([1; 16]), DriveId([2; 16])], lone.clone()];
    for sets in [vec![], vec![vec![]], vec![seventeen], uneven, vec![lone.clone(), lone]] {
        let record = DriveFormat { sets, ..four(FIRST) };
        assert_eq!(format.encode_format(&record), Err(LayoutError::CorruptedFormat("sets")));
    }
}
