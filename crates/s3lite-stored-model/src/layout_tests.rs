use crate::layout::{Distribution, DriveId, LayoutError, SystemPlace};
use crate::shards::SetHash;

#[test]
fn each_distribution_names_its_set_hash() {
    assert_eq!(Distribution::SipHashParity.set_hash(), SetHash::SipHash);
    assert_eq!(Distribution::SipHash.set_hash(), SetHash::SipHash);
    assert_eq!(Distribution::Crc32.set_hash(), SetHash::Crc32);
}

#[test]
fn the_offline_identity_is_all_ones() {
    assert_eq!(DriveId::OFFLINE, "ffffffff-ffff-ffff-ffff-ffffffffffff");
}

#[test]
fn a_new_drive_gets_the_trash_the_uploads_the_buckets_and_the_configuration() {
    let wanted = [
        SystemPlace::Trash,
        SystemPlace::Multipart,
        SystemPlace::Buckets,
        SystemPlace::Config,
    ];
    assert_eq!(SystemPlace::NEW_DRIVE, wanted);
}

#[test]
fn the_errors_of_drive_operations_read_as_the_drive_contract_writes_them() {
    let cases = [
        (LayoutError::InvalidVolume, "volume not found"),
        (LayoutError::InvalidPath, "file access denied"),
        (LayoutError::KeyTooLong, "object name too long"),
        (LayoutError::MalformedUploadId, "malformed upload id"),
        (LayoutError::NameTooLong, "file name too long"),
        (LayoutError::InvalidPartNumber, "invalid part number"),
        (LayoutError::InvalidVendorName, "invalid vendor name"),
        (LayoutError::InvalidInternalPrefix, "invalid internal metadata prefix"),
        (
            LayoutError::ForeignSystemDirectory,
            "a drive holds the system directory of another product",
        ),
        (LayoutError::TwoSystemDirectories, "drives hold two system directories"),
        (LayoutError::UnreadableRecord("why".to_string()), "why"),
        (LayoutError::NoDriveIdentity, "no drive identity"),
        (LayoutError::OfflineDrive, "drive is offline"),
        (LayoutError::UnlistedDrive, "drive is in no set"),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_distribution_is_found_by_the_name_it_is_written_with() {
    for distribution in [Distribution::SipHashParity, Distribution::SipHash, Distribution::Crc32] {
        assert_eq!(Distribution::named(distribution.name()), Some(distribution));
    }
    assert_eq!(Distribution::named("sipmod"), None);
    assert_eq!(Distribution::named(""), None);
}
