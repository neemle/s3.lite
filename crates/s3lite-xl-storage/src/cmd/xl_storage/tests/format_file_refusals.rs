use super::*;

#[tokio::test]
async fn a_format_json_that_is_not_json_is_refused_before_the_drive_is_used() {
    let (opened, _dir) = try_open_drive("bad-format", Some(r#"{"version":"1""#), ConfigHost::new(), ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(is(&error, StorageError::CorruptedFormat), "{error:#}");
}

#[tokio::test]
async fn a_format_json_that_names_a_disk_its_sets_do_not_hold_is_refused() {
    let foreign = FORMAT.replace(r#""this":"disk-a""#, r#""this":"disk-z""#);
    let (opened, _dir) = try_open_drive("unknown-disk", Some(&foreign), ConfigHost::new(), ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(error.to_string().contains("not found"), "the drive names a disk its own sets do not hold: {error:#}");
}

#[tokio::test]
async fn a_drive_that_is_not_where_its_format_json_puts_it_is_refused() {
    // format.json puts disk-a second in the first set; the endpoint says this drive is the first one.
    let misplaced = FORMAT.replace(r#""sets":[["disk-a"]]"#, r#""sets":[["other","disk-a"]]"#);
    let (opened, _dir) = try_open_drive("misplaced", Some(&misplaced), ConfigHost::new(), ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(is(&error, StorageError::InconsistentDisk), "{error:#}");
}

#[tokio::test]
async fn a_drive_that_gained_a_format_json_naming_another_place_is_inconsistent() {
    let (storage, dir) = open_unformatted_drive("ordering");
    let misplaced = FORMAT.replace(r#""sets":[["disk-a"]]"#, r#""sets":[["other","disk-a"]]"#);
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), &misplaced).unwrap();

    let error = storage.get_disk_id().unwrap_err();
    assert!(is(&error, StorageError::InconsistentDisk), "{error:#}");
    assert_eq!(storage.r_lock().disk_id, "", "an inconsistent drive remembers nothing");
}

#[tokio::test]
async fn a_drive_that_holds_the_system_volume_of_another_vendor_name_is_refused() {
    // The drive holds the volume `.s3lite.sys`; this server runs with the system directory of another vendor name.
    let (opened, dir) = try_open_drive("foreign", Some(FORMAT), ConfigHost::new(), ".acme.sys");
    let error = opened.err().unwrap();
    assert!(error.to_string().contains("of another vendor name"), "{error:#}");
    assert!(error.to_string().contains(".s3lite.sys"), "the refusal names what was found on the drive: {error:#}");
    assert!(error.to_string().contains("VENDOR_COMPAT=s3lite"), "and the setting that opens it: {error:#}");
    assert!(!std::path::Path::new(&dir.child(".acme.sys")).exists(), "nothing was created on the refused drive");
}

#[tokio::test]
async fn a_foreign_volume_is_refused_even_when_the_drive_has_its_own_format() {
    let (opened, dir) = try_open_drive("foreign-and-own", Some(FORMAT), ConfigHost::new(), ".s3lite.sys");
    drop(opened.unwrap());
    std::fs::create_dir_all(dir.child(".acme.sys")).unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let error = new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::standard()).err().unwrap();
    assert!(error.to_string().contains(".acme.sys"), "{error:#}");
    assert!(std::path::Path::new(&dir.child(".s3lite.sys/format.json")).is_file(), "the own volume is untouched");
}

#[tokio::test]
async fn a_drive_path_that_is_a_file_is_not_a_drive() {
    let dir = UnitDir::new("not-a-dir");
    let file = dir.child("a-file");
    std::fs::write(&file, b"x").unwrap();
    let mut endpoint = new_endpoint(&file).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    let error = new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()).err().unwrap();
    assert!(is(&error, StorageError::DiskNotDir), "{error:#}");
}

#[tokio::test]
async fn a_drive_path_below_a_file_names_the_answer_of_the_file_system() {
    let dir = UnitDir::new("below-a-file");
    let file = dir.child("a-file");
    std::fs::write(&file, b"x").unwrap();
    let mut endpoint = new_endpoint(&format!("{}/child/deeper", file)).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // The path leads nowhere: the drive is never created and the answer of the file system is kept.
    let error = new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()).err().unwrap();
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "{error:#}");
}

#[tokio::test]
async fn a_drive_of_a_server_that_treats_every_disk_as_the_root_disk_is_refused() {
    let mut host = ConfigHost::new();
    host.cicd = false;
    host.root_disk_threshold = u64::MAX; // S3LITE_ROOTDISK_THRESHOLD_SIZE: no drive of this server may be used
    let (opened, _dir) = try_open_drive("root-disk", Some(FORMAT), host, ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(is(&error, StorageError::DriveIsRoot), "{error:#}");
}

#[test]
fn the_disk_info_of_a_drive_that_is_the_root_disk_is_refused() {
    let dir = UnitDir::new("root-refresh");
    let mut host = ConfigHost::new();
    host.cicd = false;
    host.root_disk_threshold = u64::MAX;
    let endpoint = new_endpoint(&dir.path()).unwrap();
    let storage = format_xl::new_xl_storage_unset(&endpoint, Arc::new(host), SysDirs::new(".s3lite.sys").unwrap(), Ctx::background().child());

    let error = format_xl::refresh_disk_info(&storage).unwrap_err();
    assert!(is(&error, StorageError::DriveIsRoot), "the cache of the DiskInfo refuses a root drive too: {error:#}");
}

#[test]
fn the_disk_info_of_an_unformatted_drive_reports_that_it_is_healing() {
    let dir = UnitDir::new("unformatted-refresh");
    let storage = unopened_drive_at(&dir);

    // A drive without format.json has no ID: the DiskInfo says the drive has to be healed, and the
    // refresh itself fails so that the server does not treat it as a healthy member of a set.
    let error = format_xl::refresh_disk_info(&storage).unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
}

#[tokio::test]
async fn a_drive_reports_the_healing_tracker_it_holds() {
    use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};

    let (storage, dir) = open_drive("healing", FORMAT);
    let healing_file = dir.child(&format!("{}/{}", ".s3lite.sys/buckets", HEALING_TRACKER_FILENAME));
    assert!(storage.healing().is_none(), "a drive that never healed holds no tracker");

    // A tracker file truncated by a interrupted save is reported and ignored, not taken for a heal.
    std::fs::write(&healing_file, b"").unwrap();
    assert!(storage.healing().is_none(), "an empty tracker file heals nothing");

    // A tracker of a healing that is still running: the drive reads it back and the DiskInfo of the
    // refresh says that this drive is healing.
    let mut tracker = new_healing_tracker();
    tracker.id = DISK_ID.to_string();
    tracker.heal_id = "heal-1".to_string();
    tracker.finished = false;
    std::fs::write(&healing_file, tracker.marshal_msg(Vec::new()).unwrap()).unwrap();
    let found = storage.healing().expect("the tracker of a running heal is read back");
    assert_eq!(found.id, DISK_ID);
    assert_eq!(found.heal_id, "heal-1");
    assert!(!found.finished, "the heal of this drive has not ended");

    let info = format_xl::refresh_disk_info(&storage).unwrap();
    assert_eq!(info.id, DISK_ID, "a formatted drive names itself");
    assert!(info.healing, "a drive with a running heal reports itself as healing");

    // A tracker file that cannot be read at all is reported and ignored.
    std::fs::remove_file(&healing_file).unwrap();
    std::fs::create_dir(&healing_file).unwrap();
    assert!(storage.healing().is_none(), "a tracker that is a directory is no tracker");
}

#[tokio::test]
async fn a_drive_reads_the_metadata_of_an_object_without_its_inline_data() {
    let (storage, dir) = open_drive("read-meta", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut info = new_file_info("a/b.txt", 5, 2);
    info.volume = "photos".to_string();
    info.version_id = "11111111-1111-4111-8111-111111111111".to_string();
    info.size = 5;
    info.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    info.data = Some(b"hello".to_vec());
    info.parts = vec![ObjectPartInfo { number: 1, size: 5, actual_size: 5, mod_time: info.mod_time, ..Default::default() }];
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "a/b.txt" }, info.clone()).await.unwrap();

    let meta = dir.child("photos/a/b.txt/xl.meta");
    let buffer = storage.read_metadata(&ctx, &meta).await.unwrap();
    let whole = std::fs::read(&meta).unwrap();
    assert!(!buffer.is_empty(), "the metadata of the object is read back");
    assert!(buffer.len() < whole.len(), "the metadata read stops before the inline payload");
    assert_eq!(&whole[..buffer.len()], buffer.as_slice(), "what the drive returns is the head of xl.meta");

    // A call that is already over is answered before the file is opened.
    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = storage.read_metadata(&canceled, &meta).await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");

    // A path the drive refuses to look at at all.
    let error = storage.read_metadata(&ctx, ".").await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");

    // A file that is not there: the answer of the file system is kept.
    let error = storage.read_metadata(&ctx, &dir.child("photos/nothing/xl.meta")).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOENT), "{error:#}");

    // A directory has no metadata.
    let error = storage.read_metadata(&ctx, &dir.child("photos/a/b.txt")).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::EISDIR), "{error:#}");

    // A file that is not an xl.meta of this format is handed back as it is: the drive only skips
    // the inline payload of metadata whose header it recognizes.
    std::fs::create_dir_all(dir.child("photos/junk")).unwrap();
    std::fs::write(dir.child("photos/junk/xl.meta"), b"not an xl.meta at all").unwrap();
    let buffer = storage.read_metadata(&ctx, &dir.child("photos/junk/xl.meta")).await.unwrap();
    assert_eq!(buffer, b"not an xl.meta at all".to_vec(), "an xl.meta of an unknown header is read in full");

    // An xl.meta whose header the drive knows but whose minor version it does not: the read is
    // refused and the refusal names the file.
    std::fs::create_dir_all(dir.child("photos/newer")).unwrap();
    let mut unknown_minor = b"XL2 ".to_vec();
    unknown_minor.extend_from_slice(&[1, 0, 4, 0]);
    unknown_minor.extend_from_slice(&[0u8; 32]);
    std::fs::write(dir.child("photos/newer/xl.meta"), &unknown_minor).unwrap();
    let error = storage.read_metadata(&ctx, &dir.child("photos/newer/xl.meta")).await.unwrap_err();
    assert!(error.to_string().contains("unknown minor metadata version"), "{error:#}");
    assert!(error.to_string().contains("photos/newer/xl.meta"), "the refusal names the file: {error:#}");
}

#[tokio::test]
async fn a_metadata_file_cut_short_while_it_was_written_is_a_truncation_not_an_internal_error() {
    let (storage, dir) = open_drive("cut-meta", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // v1.1 metadata whose segment announces more bytes than the file holds: the writer stopped
    // half way, which is what a concurrent overwrite of xl.meta looks like to a reader.
    std::fs::create_dir_all(dir.child("photos/a/b.txt")).unwrap();
    let mut cut_short = b"XL2 ".to_vec();
    cut_short.extend_from_slice(&[1, 0, 1, 0]);
    cut_short.extend_from_slice(&[0xc5, 0x03, 0xe8]);
    cut_short.extend_from_slice(&[0u8; 10]);
    std::fs::write(dir.child("photos/a/b.txt/xl.meta"), &cut_short).unwrap();

    let error = storage.read_metadata(&ctx, &dir.child("photos/a/b.txt/xl.meta")).await.unwrap_err();
    assert!(s3lite_errkit::is_end_or_truncated(&error), "a cut short xl.meta stays a truncation: {error:#}");
    assert!(error.to_string().contains("photos/a/b.txt/xl.meta"), "the refusal still names the file: {error:#}");

    // v1.2 carries a CRC, so the reader clamps its second window to the size of the file and
    // then compares what it has with the announced length: a v1.2 file that stops early is
    // reported as corruption, and that stays an error worth logging.
    std::fs::create_dir_all(dir.child("photos/corrupt")).unwrap();
    let mut corrupt = b"XL2 ".to_vec();
    corrupt.extend_from_slice(&[1, 0, 2, 0]);
    corrupt.extend_from_slice(&[0xc5, 0x03, 0xe8]);
    corrupt.extend_from_slice(&[0u8; 10]);
    std::fs::write(dir.child("photos/corrupt/xl.meta"), &corrupt).unwrap();

    let error = storage.read_metadata(&ctx, &dir.child("photos/corrupt/xl.meta")).await.unwrap_err();
    assert!(!s3lite_errkit::is_end_or_truncated(&error), "a metadata shorter than it announces is corruption: {error:#}");
    assert!(error.to_string().contains("buffer shorter than expected"), "{error:#}");
}

#[tokio::test]
async fn a_drive_of_an_erasure_set_on_an_sd_card_is_opened_without_direct_io() {
    let mut host = ConfigHost::new();
    host.erasure_sd = true;
    host.testing = true;
    let (opened, _dir) = try_open_drive("erasure-sd", Some(FORMAT), host, ".s3lite.sys");
    let storage = opened.unwrap();
    assert!(!storage.o_direct, "a drive of an erasure set on an SD card never pays for O_DIRECT");
}

#[tokio::test]
async fn a_scan_of_a_drive_without_an_installed_scanner_names_the_missing_hook() {
    let (storage, _dir) = open_drive("scanner", FORMAT);
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let request = crate::host::NsScanRequest {
        cache: s3lite_types::reloc::usage_cache::DataUsageCache::default(),
        updates: Some(sender),
        scan_mode: crate::admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
    };

    let error = storage.ns_scanner(&Ctx::background(), request).await.unwrap_err();
    assert!(error.to_string().contains("data scanner is not installed"), "{error:#}");
    assert!(receiver.recv().await.is_none(), "the updates channel of a refused scan is closed");
    assert_eq!(storage.scanning.load(std::sync::atomic::Ordering::SeqCst), 0, "the drive counts no scan once the call is over");
}

#[tokio::test]
async fn the_counters_of_a_drive_live_in_extended_attributes_of_its_format_file() {
    let (storage, _dir) = open_drive("counters", FORMAT);

    assert_eq!(storage.get_delete_attribute(), 0, "a drive that never deleted counts nothing");
    storage.set_write_attribute(11).unwrap();
    storage.set_delete_attribute(7).unwrap();
    assert_eq!(storage.get_write_attribute(), 11, "the writes of this drive are remembered");
    assert_eq!(storage.get_delete_attribute(), 7, "the deletes of this drive are remembered");
}
