use super::*;

#[test]
fn strict_unit_disk_format_uses_the_first_matching_position_in_the_recorded_layout() {
    use crate::format_identity::disk_format_index_of;

    let format = parse_format_file(br#"{
        "version":"1", "format":"xl",
        "xl":{"version":"3", "this":"disk-d", "distributionAlgo":"SIPMOD+PARITY",
              "sets":[["disk-a","disk-b"],["disk-c","disk-d"],["disk-d"]]}
    }"#).unwrap();

    assert!(!format.legacy());
    assert_eq!(disk_format_index_of(&format, &format.erasure.this).unwrap(), (1, 1));
    assert_eq!(disk_format_index_of(&format, "disk-a").unwrap(), (0, 0));
    let absent = disk_format_index_of(&format, "disk-z").unwrap_err();
    assert_eq!(absent.to_string(), "DriveID: disk-z not found");
}

#[test]
fn strict_unit_disk_format_rejects_empty_offline_and_out_of_layout_drive_ids() {
    use crate::format_identity::{disk_format_index_of, DiskFormat, OFFLINE_DISK_UUID};

    let format = parse_format_file(br#"{"xl":{"sets":[["disk-a"],["disk-b","extra"]]}}"#).unwrap();
    let empty = disk_format_index_of(&format, "").unwrap_err();
    assert!(is(&empty, StorageError::DiskNotFound));
    let offline = disk_format_index_of(&format, OFFLINE_DISK_UUID).unwrap_err();
    assert_eq!(offline.to_string(), format!("DriveID: {OFFLINE_DISK_UUID} is offline"));
    assert_eq!(disk_format_index_of(&format, "disk-b").unwrap(), (1, 0));
    assert_eq!(disk_format_index_of(&format, "extra").unwrap_err().to_string(), "DriveID: extra not found");
    let without_layout = parse_format_file(br#"{"version":"1","format":"xl"}"#).unwrap();
    assert_eq!(without_layout, DiskFormat::default());
    assert_eq!(disk_format_index_of(&without_layout, "disk-a").unwrap_err().to_string(), "DriveID: disk-a not found");
}

#[test]
fn strict_unit_storage_path_guards_enforce_component_length_and_reject_single_dot_paths() {
    use crate::cmd::xl_storage::format_xl::{check_path_length, is_valid_volname};

    for path in [".", "..", "/"] {
        assert!(is(&check_path_length(path).unwrap_err(), StorageError::FileAccessDenied), "{path}");
    }
    let at_limit = "é".repeat(255);
    assert!(check_path_length(&format!("{at_limit}/{at_limit}")).is_ok());
    let too_long = format!("bucket/{at_limit}x/object");
    assert!(is(&check_path_length(&too_long).unwrap_err(), StorageError::FileNameTooLong));
    assert!(!is_valid_volname("ab"));
    assert!(is_valid_volname("abc"));
}

#[test]
fn strict_unit_empty_drive_path_is_rejected_before_resolving_it() {
    use crate::cmd::xl_storage::format_xl::get_valid_path;
    use s3lite_types::domain::types::typed_errors::RequestError;

    let host = PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() };
    let error = get_valid_path(&host, "").unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
}

#[test]
fn a_relative_drive_path_is_resolved_against_the_working_directory_and_refused_when_that_cannot_be_read() {
    use crate::cmd::xl_storage::format_xl::get_valid_path_in;

    let host = PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() };
    let dir = UnitDir::new("relative-drive");
    std::fs::create_dir(dir.child("drive")).unwrap();

    let working = std::path::PathBuf::from(dir.path());
    let resolved = get_valid_path_in(&host, "drive", &mut || Ok(working.clone())).unwrap();
    assert_eq!(resolved, dir.child("drive"), "a relative path is made absolute below the working directory");

    let error = get_valid_path_in(&host, "drive", &mut || Err(std::io::Error::from_raw_os_error(libc::ENOENT))).unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOENT), "a working directory that cannot be read leaves a relative path unresolved, and nothing is made: {error:#}");

    let mut asked = false;
    let absolute = get_valid_path_in(&host, &dir.path(), &mut || { asked = true; Err(std::io::Error::from_raw_os_error(libc::ENOENT)) }).unwrap();
    assert_eq!(absolute, dir.path(), "an absolute path is taken as it is");
    assert!(!asked, "and the working directory is not even asked for");
}

#[test]
fn strict_unit_inline_cleanup_finds_only_unreferenced_keys_and_surfaces_invalid_format() {
    use crate::cmd::xl_storage::error_glob::{abandoned_base_dir, stale_inline_entries};
    use s3lite_types::cmd::XlMetaInlineData;

    let mut meta = XlMetaV2::default();
    assert!(stale_inline_entries(&meta, &[]).unwrap().is_empty());
    for key in ["referenced", "stale-a", "stale-b"] {
        meta.data.replace(key, key.as_bytes());
    }
    let wanted = ["referenced".to_owned(), "absent".to_owned(), "referenced".to_owned()];
    let mut stale = stale_inline_entries(&meta, &wanted).unwrap();
    stale.sort();
    assert_eq!(stale, ["stale-a", "stale-b"]);
    assert_eq!(meta.data.find("stale-a"), Some(b"stale-a".as_slice()));
    assert_eq!(abandoned_base_dir("/drive/bucket", "prefix/object"), "/drive/bucket/prefix/object/");

    meta.data = XlMetaInlineData(vec![0xff, 0x80]);
    let error = stale_inline_entries(&meta, &wanted).unwrap_err();
    assert_eq!(error.to_string(), "xlMetaInlineData: unknown version");
}

#[test]
fn strict_unit_metadata_removal_ignores_missing_objects_and_propagates_missing_restore_expiry() {
    const VERSION: &str = "11111111-1111-4111-8111-111111111111";
    const DATA_DIR: &str = "22222222-2222-4222-8222-222222222222";
    let mut meta = XlMetaV2::default();
    let version = strict_unit_version(VERSION, DATA_DIR, 1_000);
    assert_eq!(XlStorage::remove_version_from_meta(&mut meta, &version).unwrap(), None);

    let mut expiry = version.clone();
    expiry.expire_restored = true;
    expiry.deleted = true;
    let error = XlStorage::remove_version_from_meta(&mut meta, &expiry).unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound));
    assert!(meta.versions.is_empty());

    meta.add_version(version.clone()).unwrap();
    assert_eq!(XlStorage::remove_version_from_meta(&mut meta, &version).unwrap().as_deref(), Some(DATA_DIR));
    assert!(meta.versions.is_empty());
}

#[test]
fn strict_unit_inline_removal_clears_version_and_legacy_directory_keys() {
    use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

    let mut meta = XlMetaV2::default();
    for key in [NULL_VERSION_ID, "explicit-version", "null-dir", "explicit-dir", "unrelated"] {
        meta.data.replace(key, key.as_bytes());
    }
    XlStorage::drop_inline_data(&mut meta, &FileInfo::default(), "null-dir");
    assert!(meta.data.find(NULL_VERSION_ID).is_none());
    assert!(meta.data.find("null-dir").is_none());
    assert_eq!(meta.data.find("explicit-dir"), Some(b"explicit-dir".as_slice()));

    let explicit = FileInfo { version_id: "explicit-version".to_owned(), ..Default::default() };
    XlStorage::drop_inline_data(&mut meta, &explicit, "explicit-dir");
    assert!(meta.data.find("explicit-version").is_none());
    assert!(meta.data.find("explicit-dir").is_none());
    assert_eq!(meta.data.find("unrelated"), Some(b"unrelated".as_slice()));
}

#[test]
fn strict_unit_renamed_null_version_tracks_old_tier_content_only_for_an_overwrite() {
    use crate::cmd::xl_storage::error_glob::add_renamed_version;
    use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

    const OLD_DIR: &str = "22222222-2222-4222-8222-222222222222";
    const NEW_DIR: &str = "33333333-3333-4333-8333-333333333333";
    const FREE_VERSION: &str = "44444444-4444-4444-8444-444444444444";
    const EXPLICIT: &str = "55555555-5555-4555-8555-555555555555";
    let mut old = strict_unit_version("", OLD_DIR, 1_000);
    old.transition_status = "complete".to_owned();
    old.transition_tier = "COLD".to_owned();
    old.transitioned_obj_name = "remote/object".to_owned();
    old.transition_version_id = "remote-version".to_owned();
    let mut base = XlMetaV2::default();
    base.add_version(old).unwrap();

    let mut replacement = strict_unit_version("", NEW_DIR, 2_000);
    replacement.set_tier_free_version_id(FREE_VERSION);
    let mut overwritten = base.clone();
    add_renamed_version(&mut overwritten, &replacement, false, &mut RenameDataResp::default()).unwrap();
    let (_, current) = overwritten.find_version_str(NULL_VERSION_ID).unwrap();
    assert_eq!(current.get_data_dir(), NEW_DIR);
    let (_, marker) = overwritten.find_version_str(FREE_VERSION).unwrap();
    let marker_info = marker.to_file_info("bucket", "object", false).unwrap();
    assert!(marker_info.tier_free_version());
    assert_eq!(marker_info.transition_tier, "COLD");
    assert_eq!(marker_info.transitioned_obj_name, "remote/object");
    assert_eq!(marker_info.transition_version_id, "remote-version");

    let mut restored = base.clone();
    let mut restore = replacement.clone();
    restore.metadata.insert(
        "x-amz-restore".to_owned(),
        r#"ongoing-request="false", expiry-date="Wed, 01 Jan 2031 00:00:00 GMT""#.to_owned(),
    );
    assert!(restore.is_restore_obj_req());
    add_renamed_version(&mut restored, &restore, false, &mut RenameDataResp::default()).unwrap();
    assert!(is(&restored.find_version_str(FREE_VERSION).unwrap_err(), StorageError::FileVersionNotFound));

    let mut healed = base.clone();
    let mut heal = replacement.clone();
    heal.set_healing();
    let mut response = RenameDataResp::default();
    add_renamed_version(&mut healed, &heal, true, &mut response).unwrap();
    assert!(response.old_data_dir.is_empty());
    assert!(is(&healed.find_version_str(FREE_VERSION).unwrap_err(), StorageError::FileVersionNotFound));

    replacement.version_id = EXPLICIT.to_owned();
    add_renamed_version(&mut base, &replacement, false, &mut RenameDataResp::default()).unwrap();
    assert_eq!(base.find_version_str(EXPLICIT).unwrap().1.get_data_dir(), NEW_DIR);
    assert_eq!(base.find_version_str(NULL_VERSION_ID).unwrap().1.get_data_dir(), OLD_DIR);
    assert!(is(&base.find_version_str(FREE_VERSION).unwrap_err(), StorageError::FileVersionNotFound));
}

#[test]
fn the_direct_io_probe_is_skipped_on_the_file_system_that_is_known_to_support_it() {
    let storage = unopened_drive();

    storage.check_o_direct_disk_support("XFS").unwrap();
    assert!(storage.host.os_metrics().report().life_time_ops.is_none(), "the probe issued no OS calls");
}

#[tokio::test]
async fn trash_cleanup_can_stop_while_the_drive_has_no_pending_purges() {
    let storage = unopened_drive();
    let shutdown = storage.immediate_purge_cancel.clone();
    let cleanup = storage.cleanup_trash_immediate_callers(&shutdown);
    let cancel = async {
        tokio::task::yield_now().await;
        shutdown.cancel();
    };

    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        tokio::join!(cleanup, cancel);
    }).await.unwrap();
    assert!(storage.immediate_purge.is_closed());
}

#[test]
fn strict_unit_get_disk_info_rejects_a_nul_path_before_filesystem_access() {
    let host = PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() };
    let error = crate::cmd::xl_storage::err_error::get_disk_info(&host, "invalid\0path").unwrap_err();
    let io_error = s3lite_errkit::find::<_, std::io::Error>(&error).expect("the OS path conversion rejects NUL");
    assert_eq!(io_error.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn a_directory_of_the_drive_is_empty_only_when_it_holds_nothing() {
    let drive = unopened_drive();
    let empty = UnitDir::new("empty");
    let full = UnitDir::new("full");
    std::fs::write(full.child("part.1"), b"x").unwrap();
    std::fs::create_dir(full.child("prefix")).unwrap();
    let absent = empty.child("absent");
    let host = &*drive.host;

    assert!(is_dir_empty(host, &empty.path(), true), "the listing of the directory answers with nothing");
    assert!(!is_dir_empty(host, &full.path(), true), "the listing of the directory answers with its object");
    assert!(!is_dir_empty(host, &absent, true), "a directory that is not here is not reported empty");

    assert!(is_dir_empty(host, &empty.path(), false), "a directory with no entry carries only its own two links");
    assert!(!is_dir_empty(host, &full.path(), false), "an entry inside the directory raises its link count");
    assert!(!is_dir_empty(host, &absent, false), "a directory that is not here cannot be measured");

    let file = empty.child("a-file");
    std::fs::write(&file, b"x").unwrap();
    assert!(!is_dir_empty(host, &file, false), "a file is not a directory, however empty it is");
}

#[test]
fn the_metadata_of_a_destination_is_read_as_v2_and_dropped_when_it_cannot_be_read() {
    let drive = unopened_drive();
    let ctx = Ctx::background();
    let settings = drive.host.xl_meta_settings();
    let (_, meta_buf) = XlMetaV2::encode_file_info(settings, strict_unit_version("11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222", 1_000)).unwrap();

    let (meta, preserved) = drive.parse_dst_meta(&ctx, &meta_buf, "/drive/bucket/obj/xl.meta");
    assert!(!preserved, "a v2 meta is not legacy data");
    assert_eq!(meta.versions.len(), 1, "the version the destination already holds is read back");

    let mut broken = meta_buf[..8].to_vec();
    broken.extend_from_slice(b"this is not a meta at all");
    let (meta, preserved) = drive.parse_dst_meta(&ctx, &broken, "/drive/bucket/obj/xl.meta");
    assert!(!preserved, "a corrupt meta does not become legacy data");
    assert!(meta.versions.is_empty(), "a v2 meta that cannot be decoded is dropped");

    let (meta, preserved) = drive.parse_dst_meta(&ctx, b"hello", "/drive/bucket/obj/xl.meta");
    assert!(!preserved, "content of no known format is dropped");
    assert!(meta.versions.is_empty(), "nothing is carried over from content of no known format");
}
