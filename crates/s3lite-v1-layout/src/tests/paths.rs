//! Node 1 part 3, node 1C sections 1, 3, 4 and 7: the places of a drive and the names inside them.

use super::spelled;
use super::support::{bytes, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DataDirId, LayoutError, ObjectFile, PartHome, StoredEntry, SystemPlace};

const ID: &str = "0a2c100e-2598-4cae-8aa1-492c221e51a2";

#[test]
fn every_system_place_lies_under_the_system_directory() {
    let format = layout(spelled("{v}"));
    let id = bytes(ID);
    for (place, path) in [
        (SystemPlace::FormatRecord, spelled(".{v}.sys/format.json").to_string()),
        (SystemPlace::FormatStaging(id), format!("{}/{ID}", spelled(".{v}.sys"))),
        (SystemPlace::Staging(id), format!("{}/tmp/{ID}", spelled(".{v}.sys"))),
        (SystemPlace::Trash, spelled(".{v}.sys/tmp/.trash").to_string()),
        (SystemPlace::TrashEntry(id), format!("{}/tmp/.trash/{ID}", spelled(".{v}.sys"))),
        (SystemPlace::OldStagingRoot, spelled(".{v}.sys/tmp-old").to_string()),
        (SystemPlace::OldStaging(id), format!("{}/tmp-old/{ID}", spelled(".{v}.sys"))),
        (SystemPlace::Multipart, spelled(".{v}.sys/multipart").to_string()),
        (SystemPlace::Config, spelled(".{v}.sys/config").to_string()),
        (SystemPlace::Buckets, spelled(".{v}.sys/buckets").to_string()),
        (SystemPlace::BatchJobs, spelled(".{v}.sys/batch-jobs").to_string()),
        (SystemPlace::PoolState, spelled(".{v}.sys/pool.bin").to_string()),
        (SystemPlace::HealProgress, spelled(".{v}.sys/buckets/.healing.bin").to_string()),
        (
            SystemPlace::PendingRepairs,
            spelled(".{v}.sys/buckets/.heal/mrf/list.bin").to_string(),
        ),
    ] {
        assert_eq!(format.system_path(place), path);
    }
}

#[test]
fn the_files_of_an_object_are_named_inside_its_directory() {
    let format = layout("");
    let data = DataDirId(bytes(ID));
    for (file, path) in [
        (ObjectFile::Record, "b/o/xl.meta".to_string()),
        (ObjectFile::OldestRecord, "b/o/xl.json".to_string()),
        (ObjectFile::RecordBackup(data), format!("b/o/{ID}/xl.meta.bkp")),
        (
            ObjectFile::Part(PartHome::DataDirectory(data), 1),
            format!("b/o/{ID}/part.1"),
        ),
        (
            ObjectFile::Part(PartHome::Converted, 2),
            "b/o/legacy/part.2".to_string(),
        ),
        (ObjectFile::Part(PartHome::Unconverted, 3), "b/o/part.3".to_string()),
        (ObjectFile::PartRecord(data, 10000), format!("b/o/{ID}/part.10000.meta")),
    ] {
        assert_eq!(format.file_path("b/o", file).unwrap(), path);
    }
}

#[test]
fn a_part_number_runs_from_1_to_10000() {
    let format = layout("");
    let data = DataDirId(bytes(ID));
    for number in [0, 10001, u32::MAX] {
        for file in [
            ObjectFile::Part(PartHome::DataDirectory(data), number),
            ObjectFile::PartRecord(data, number),
        ] {
            assert_eq!(format.file_path("b/o", file), Err(LayoutError::InvalidPartNumber));
        }
    }
}

#[test]
fn the_part_files_and_part_records_of_a_number_carry_it() {
    let format = layout("");
    for (name, number) in [
        ("part.1", 1),
        ("part.10000", 10000),
        ("part.7.meta", 7),
        ("part.007", 7),
        ("part.007.meta", 7),
    ] {
        assert_eq!(format.part_number(name), Some(number), "{name}");
    }
    for name in [
        "part.0",
        "part.000",
        "part.+1",
        "part.-1",
        "part. 1",
        "part.1.tmp",
        "part.1.meta.meta",
        "part..meta",
        "part.10001",
        "part.",
        "part",
        "Part.1",
        "part.99999999999999999999",
    ] {
        assert_eq!(format.part_number(name), None, "{name}");
    }
}

#[test]
fn an_entry_name_says_what_it_can_be() {
    let format = layout("");
    for (name, entry) in [
        ("xl.meta", StoredEntry::Record),
        ("xl.json", StoredEntry::OldestRecord),
        ("xl.meta.bkp", StoredEntry::DataFile),
        ("part.1", StoredEntry::DataFile),
        ("part.1.meta", StoredEntry::DataFile),
        ("part.x", StoredEntry::DataFile),
        (ID, StoredEntry::DataDirectory(DataDirId(bytes(ID)))),
        ("legacy", StoredEntry::ConvertedData),
        (
            ".writable-check-635c94a5-cd73-4863-8db3-e84ca708dfc1.tmp",
            StoredEntry::ProbeFile,
        ),
    ] {
        assert_eq!(format.entry(name), entry, "{name}");
    }
}

#[test]
fn another_spelling_of_a_uuid_is_told_apart_because_cleanup_removes_it() {
    let format = layout("");
    for name in [
        "0A2C100E-2598-4CAE-8AA1-492C221E51A2",
        "0a2c100e25984cae8aa1492c221e51a2",
        "0A2C100E25984CAE8AA1492C221E51A2",
        "{0a2c100e-2598-4cae-8aa1-492c221e51a2}",
        "urn:uuid:0a2c100e-2598-4cae-8aa1-492c221e51a2",
        "URN:UUID:0A2C100E-2598-4CAE-8AA1-492C221E51A2",
    ] {
        assert_eq!(format.entry(name), StoredEntry::OtherUuidSpelling, "{name}");
    }
}

#[test]
fn a_name_of_no_known_form_is_something_else() {
    let format = layout("");
    for name in [
        "XL.META",
        "xl.meta.tmp",
        "partial",
        "Legacy",
        ".writable-check-x",
        "writable-check-x.tmp",
        "0a2c100e-2598-4cae-8aa1-492c221e51a",
        "",
    ] {
        assert_eq!(format.entry(name), StoredEntry::Other, "{name}");
    }
}

#[test]
fn a_part_outside_a_data_directory_keeps_to_the_same_numbers() {
    let format = layout("");
    for home in [PartHome::Converted, PartHome::Unconverted] {
        let refused = format.file_path("b/o", ObjectFile::Part(home, 0));
        assert_eq!(refused, Err(LayoutError::InvalidPartNumber), "{home:?}");
    }
}

#[test]
fn no_file_path_leads_out_of_the_drive() {
    let format = layout("");
    for directory in [
        "", "/", "/etc", "b//o", "b/o/", ".", "..", "../b", "b/../..", "b/./o", "b/ .. /o", "b\\..\\o", "b/o\0",
    ] {
        let refused = format.file_path(directory, ObjectFile::Record);
        assert_eq!(refused, Err(LayoutError::InvalidPath), "{directory:?}");
    }
    let long = format!("b/{}", "n".repeat(256));
    assert_eq!(
        format.file_path(&long, ObjectFile::Record),
        Err(LayoutError::NameTooLong)
    );
}
