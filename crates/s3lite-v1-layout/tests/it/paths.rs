use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DataDirId, LayoutError, ObjectFile, PartHome, StoredEntry, SystemPlace};
use s3lite_v1_layout::V1Layout;

const ID: [u8; 16] = [0xab; 16];
const TEXT: &str = "abababab-abab-abab-abab-abababababab";

#[test]
fn every_system_place_lies_below_the_system_directory() {
    let layout = V1Layout::default();
    let cases = [
        (SystemPlace::FormatRecord, "format.json".to_string()),
        (SystemPlace::FormatStaging(ID), TEXT.to_string()),
        (SystemPlace::Staging(ID), format!("tmp/{TEXT}")),
        (SystemPlace::Trash, "tmp/.trash".to_string()),
        (SystemPlace::TrashEntry(ID), format!("tmp/.trash/{TEXT}")),
        (SystemPlace::OldStagingRoot, "tmp-old".to_string()),
        (SystemPlace::OldStaging(ID), format!("tmp-old/{TEXT}")),
        (SystemPlace::Multipart, "multipart".to_string()),
        (SystemPlace::Config, "config".to_string()),
        (SystemPlace::Buckets, "buckets".to_string()),
        (SystemPlace::BatchJobs, "batch-jobs".to_string()),
        (SystemPlace::PoolState, "pool.bin".to_string()),
        (SystemPlace::HealProgress, "buckets/.healing.bin".to_string()),
        (SystemPlace::PendingRepairs, "buckets/.heal/mrf/list.bin".to_string()),
    ];
    for (place, below) in cases {
        assert_eq!(layout.system_path(place), format!(".s3lite.sys/{below}"));
    }
}

#[test]
fn the_files_of_an_object_lie_beside_its_record() {
    let layout = V1Layout::default();
    let data = DataDirId(ID);
    let cases = [
        (ObjectFile::Record, "xl.meta".to_string()),
        (ObjectFile::OldestRecord, "xl.json".to_string()),
        (ObjectFile::RecordBackup(data), format!("{TEXT}/xl.meta.bkp")),
        (ObjectFile::Part(PartHome::DataDirectory(data), 1), format!("{TEXT}/part.1")),
        (ObjectFile::Part(PartHome::Converted, 2), "legacy/part.2".to_string()),
        (ObjectFile::Part(PartHome::Unconverted, 10_000), "part.10000".to_string()),
        (ObjectFile::PartRecord(data, 3), format!("{TEXT}/part.3.meta")),
    ];
    for (file, below) in cases {
        assert_eq!(layout.file_path("bucket/key", file), Ok(format!("bucket/key/{below}")));
    }
}

#[test]
fn a_part_number_outside_one_to_ten_thousand_has_no_file() {
    let layout = V1Layout::default();
    let data = DataDirId(ID);
    let homes = [PartHome::DataDirectory(data), PartHome::Converted, PartHome::Unconverted];
    for number in [0, 10_001] {
        let files = homes.map(|home| ObjectFile::Part(home, number));
        for file in files.into_iter().chain([ObjectFile::PartRecord(data, number)]) {
            assert_eq!(layout.file_path("bucket/key", file), Err(LayoutError::InvalidPartNumber));
        }
    }
}

#[test]
fn a_file_is_not_placed_in_a_directory_that_would_move() {
    let layout = V1Layout::default();
    let refused = layout.file_path("bucket/../key", ObjectFile::Record);
    assert_eq!(refused, Err(LayoutError::InvalidPath));
}

#[test]
fn a_part_number_is_read_from_a_part_file_or_its_record() {
    let layout = V1Layout::default();
    let cases = [("part.7", Some(7)), ("part.007.meta", Some(7)), ("part.10000", Some(10_000))];
    for (name, number) in cases {
        assert_eq!(layout.part_number(name), number, "{name}");
    }
    for name in ["xl.meta", "part.", "part.+1", "part.0", "part.10001", "part.99999999999"] {
        assert_eq!(layout.part_number(name), None, "{name}");
    }
}

#[test]
fn an_entry_name_says_what_the_entry_is() {
    let layout = V1Layout::default();
    let cases = [
        ("xl.meta", StoredEntry::Record),
        ("xl.json", StoredEntry::OldestRecord),
        ("xl.meta.bkp", StoredEntry::DataFile),
        ("part.1", StoredEntry::DataFile),
        ("legacy", StoredEntry::ConvertedData),
        (".writable-check-1.tmp", StoredEntry::ProbeFile),
        (".writable-check-1", StoredEntry::Other),
        (TEXT, StoredEntry::DataDirectory(DataDirId(ID))),
        ("ABABABAB-abab-abab-abab-abababababab", StoredEntry::OtherUuidSpelling),
        ("abababababababababababababababab", StoredEntry::OtherUuidSpelling),
        ("abababab-abab-abab-abab-abababababaz", StoredEntry::Other),
        ("photo.jpg", StoredEntry::Other),
    ];
    for (name, entry) in cases {
        assert_eq!(layout.entry(name), entry, "{name}");
    }
}

#[test]
fn a_folder_key_is_stored_under_its_marked_name() {
    let layout = V1Layout::default();
    assert_eq!(layout.stored_name("a/b/"), Ok("a/b__XLDIR__".to_string()));
    assert_eq!(layout.object_key("a/b__XLDIR__"), "a/b/");
    assert_eq!(layout.stored_name("a/b"), Ok("a/b".to_string()));
    assert_eq!(layout.object_key("a/b"), "a/b");
    assert_eq!(layout.object_directory("bucket", "a/b/"), Ok("bucket/a/b__XLDIR__".to_string()));
}

#[test]
fn a_key_that_would_leave_its_directory_is_refused() {
    let layout = V1Layout::default();
    for key in ["", "//", "a//b", "a/../b", "a/ . /b", "a\\..\\b", "a\0b"] {
        assert_eq!(layout.stored_name(key), Err(LayoutError::InvalidPath), "{key:?}");
    }
}

/// A leading slash is kept in the stored name and dropped when the path is joined; only a write refuses it.
#[test]
fn a_leading_slash_is_joined_away_and_refused_only_when_writing() {
    let layout = V1Layout::default();
    assert_eq!(layout.stored_name("/a"), Ok("/a".to_string()));
    assert_eq!(layout.stored_name("/"), Ok("__XLDIR__".to_string()));
    assert_eq!(layout.object_directory("bucket", "/a"), Ok("bucket/a".to_string()));
    assert_eq!(layout.object_directory("bucket", "/"), Ok("bucket/__XLDIR__".to_string()));
    for key in ["/", "/a"] {
        assert_eq!(layout.check_write_key(key), Err(LayoutError::InvalidPath), "{key:?}");
    }
}

#[test]
fn a_segment_holds_at_most_255_characters_counting_the_folder_mark() {
    let layout = V1Layout::default();
    assert!(layout.stored_name(&"é".repeat(255)).is_ok());
    assert_eq!(layout.stored_name(&"a".repeat(256)), Err(LayoutError::NameTooLong));
    let folder = format!("{}/", "a".repeat(250));
    assert_eq!(layout.stored_name(&folder), Err(LayoutError::NameTooLong));
}

#[test]
fn a_written_key_is_at_most_1024_bytes() {
    let layout = V1Layout::default();
    let longest = ["a".repeat(204).as_str(); 5].join("/");
    assert_eq!(layout.check_write_key(&longest), Ok(()));
    let longer = format!("{longest}a");
    assert_eq!(layout.check_write_key(&longer), Err(LayoutError::KeyTooLong));
    assert_eq!(layout.check_write_key("a//b"), Err(LayoutError::InvalidPath));
}

#[test]
fn a_volume_is_a_bucket_or_a_path_below_the_system_directory() {
    let layout = V1Layout::default();
    let nested = layout.object_directory(".s3lite.sys/buckets", "key");
    assert_eq!(nested, Ok(".s3lite.sys/buckets/key".to_string()));
    for bucket in ["ab", "bucket/nested", "a..b/..", "bucket\0"] {
        assert_eq!(layout.object_directory(bucket, "key"), Err(LayoutError::InvalidVolume), "{bucket:?}");
    }
    let long = layout.object_directory(&"b".repeat(256), "key");
    assert_eq!(long, Err(LayoutError::NameTooLong));
    assert_eq!(layout.object_directory("bucket", ".."), Err(LayoutError::InvalidPath));
}
