use super::*;

#[tokio::test]
async fn a_raw_read_of_the_drive_reads_a_whole_file_and_refuses_what_is_not_one() {
    let drive = drive("read-all", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_all(&ctx, "photos", "short.txt", b"body".to_vec()).await.unwrap();
    let big: Vec<u8> = (0..5_000).map(|index| (index % 251) as u8).collect();
    storage.write_all(&ctx, "photos", "big.bin", big.clone()).await.unwrap();
    std::fs::create_dir_all(drive.directory.join("photos").join("a-dir")).unwrap();

    // A file up to the pooled metadata buffer and a file above it are both read whole.
    assert_eq!(storage.read_all(&ctx, "photos", "short.txt").await.unwrap(), b"body".to_vec());
    assert_eq!(storage.read_all(&ctx, "photos", "big.bin").await.unwrap(), big, "a file bigger than the pooled buffer is read whole as well");

    // A directory opens but is not a file: the read answers as for a missing file.
    let error = storage.read_all(&ctx, "photos", "a-dir").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // A call that is already over is refused before the disk is touched.
    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = storage.read_all(&canceled, "photos", "short.txt").await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");

    // A volume that can name no directory, and a name the file system cannot hold, are refused outright.
    for volume in ["", ".."] {
        let error = storage.read_all(&canceled, volume, "short.txt").await.unwrap_err();
        assert!(is(&error, StorageError::VolumeNotFound), "{volume:?}: {error:#}");
    }
    let error = storage.read_all(&ctx, "photos", &"y".repeat(256)).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn a_raw_read_names_the_reason_a_file_cannot_be_opened() {
    let drive = drive("read-open", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_all(&ctx, "photos", "notes.txt", b"body".to_vec()).await.unwrap();

    // A file below a volume the drive does not hold is missing because the volume is.
    let error = storage.read_all(&ctx, "no-such-volume", "notes.txt").await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A missing file below an existing volume, and a path that walks below a file, both answer a missing file.
    let error = storage.read_all(&ctx, "photos", "gone.txt").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    let error = storage.read_all(&ctx, "photos", "notes.txt/below").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // The system directory of the drive skips the access check: nothing below it is ever a missing volume.
    let error = storage.read_all(&ctx, ".s3lite.sys", "no-such-file").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // An error the drive has no mapping for is the error of the disk itself.
    std::os::unix::fs::symlink("loop", drive.directory.join("photos").join("loop")).unwrap();
    let error = storage.read_all(&ctx, "photos", "loop").await.unwrap_err();
    assert!(!is(&error, StorageError::FileNotFound) && !is(&error, StorageError::VolumeNotFound), "{error:#}");
    assert!(error.to_string().contains("os error 40"), "a symbolic link that names itself is the open error of the disk: {error:#}");
}

#[tokio::test]
async fn the_format_of_an_opened_drive_is_answered_from_the_cache_of_its_open() {
    let formatted = drive("read-format", true);
    let storage = formatted.storage.clone();
    let ctx = Ctx::background();

    assert_eq!(storage.read_all(&ctx, ".s3lite.sys", "format.json").await.unwrap(), FORMAT.as_bytes().to_vec(), "the format read when the drive was opened is what the drive answers");
    put_file(&formatted.directory, ".s3lite.sys", "usage.json", b"other");
    assert_eq!(storage.read_all(&ctx, ".s3lite.sys", "usage.json").await.unwrap(), b"other".to_vec(), "any other path below the system directory is read from the disk");

    // A drive that was never formatted has nothing cached; its missing format file is a missing file.
    let bare = drive("read-format-bare", false);
    let error = bare.storage.read_all(&ctx, ".s3lite.sys", "format.json").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
}

#[tokio::test]
async fn reading_a_slice_of_a_file_can_verify_the_whole_file_against_bitrot() {
    let drive = drive("read-file", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_all(&ctx, "photos", "notes.txt", b"abcdefghij".to_vec()).await.unwrap();

    let mut hasher = SHA256.new();
    hasher.write_from(b"abcdefghij").unwrap();
    let mut verifier = BitrotVerifier { algorithm: SHA256, sum: hasher.sum(&[]) };
    let mut middle = [0u8; 4];
    let read = storage.read_file(&ctx, &StoragePath::new("photos", "notes.txt"), FileSlice { offset: 3, buf: &mut middle }, Some(&mut verifier)).await.unwrap();
    assert_eq!((read, &middle), (4, b"defg"), "the caller gets its slice while the whole file is hashed");

    let mut hasher = SHA256.new();
    hasher.write_from(b"abcdefghxy").unwrap();
    let mut wrong = BitrotVerifier { algorithm: SHA256, sum: hasher.sum(&[]) };
    let error = storage.read_file(&ctx, &StoragePath::new("photos", "notes.txt"), FileSlice { offset: 3, buf: &mut middle }, Some(&mut wrong)).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "a sum that does not match the bytes of the drive is bitrot: {error:#}");

    // The whole file has to be hashed, so the slice the caller asks for has to lie inside it: a slice
    // that runs past the end of the file cannot be read and cannot be verified.
    storage.write_all(&ctx, "photos", "short.txt", b"abcde".to_vec()).await.unwrap();
    let mut short = SHA256.new();
    short.write_from(b"abcde").unwrap();
    let mut short_verifier = BitrotVerifier { algorithm: SHA256, sum: short.sum(&[]) };
    let error = storage.read_file(&ctx, &StoragePath::new("photos", "short.txt"), FileSlice { offset: 3, buf: &mut middle }, Some(&mut short_verifier)).await.unwrap_err();
    assert!(s3lite_errkit::is_stream_end(&error), "the file ends before the slice the caller asked for: {error:#}");

    // A read of nothing is not an end of file.
    let mut nothing: [u8; 0] = [];
    assert_eq!(storage.read_file(&ctx, &StoragePath::new("photos", "notes.txt"), FileSlice { offset: 0, buf: &mut nothing }, None).await.unwrap(), 0);
}

#[tokio::test]
async fn reading_a_slice_refuses_a_path_the_drive_cannot_open() {
    let drive = drive("read-file-open", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut head = [0u8; 4];
    let error = storage.read_file(&ctx, &StoragePath::new("photos", "gone.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // A volume the drive does not hold is told before any file is opened.
    let error = storage.read_file(&ctx, &StoragePath::new("no-such-volume", "notes.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume name that can name no directory, and a name segment the file system cannot hold.
    let error = storage.read_file(&ctx, &StoragePath::new("..", "notes.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = storage.read_file(&ctx, &StoragePath::new("photos", &"z".repeat(256)), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn an_update_of_the_metadata_names_the_version_that_is_not_there() {
    let drive = drive("update-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let user = HashMap::from([("author".to_string(), "pavel".to_string())]);

    // An object with no metadata at all: the current version misses a file, a version named by its id misses a version.
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "none"), FileInfo { metadata: user.clone(), ..Default::default() }, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "an object without metadata has no current version to update: {error:#}");
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "none"), FileInfo { version_id: V1.to_string(), metadata: user.clone(), ..Default::default() }, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");

    // A metadata file that is not an xl.meta of the format this drive writes cannot be updated either.
    put_file(&drive.directory, "photos", "junk/xl.meta", b"not an xl.meta at all");
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "junk"), FileInfo { version_id: V1.to_string(), metadata: user.clone(), ..Default::default() }, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "a metadata file of another format holds no version of this drive: {error:#}");

    // A version that is there is updated; a caller that does not want the persistence of the drive gets a plain write.
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), inline_version("photos", "obj", V1, b"body")).await.unwrap();
    let updated = FileInfo { volume: "photos".to_string(), name: "obj".to_string(), version_id: V1.to_string(), metadata: user, ..Default::default() };
    disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), updated, UpdateMetadataOpts { no_persistence: true, ..Default::default() }).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "obj", V1).await;
    assert_eq!(read.metadata.get("author").map(String::as_str), Some("pavel"), "an update without persistence still reaches the disk");
    assert_eq!((read.version_id.as_str(), read.size), (V1, 4), "the update changed the metadata of the version and nothing else");
}

#[tokio::test]
async fn the_first_metadata_of_an_object_is_written_on_its_own() {
    let drive = drive("fresh-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.make_vol(&ctx, "copies".to_string()).await.unwrap();

    // A fresh version writes its xl.meta without reading an old one: the object starts with exactly that version.
    let mut first = inline_version("photos", "first", V1, b"first");
    first.fresh = true;
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "first"), first).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "first", V1).await;
    assert_eq!((read.version_id.as_str(), read.size), (V1, 5), "the fresh version is the whole object: {read:?}");

    // The original volume of the request is checked when it is named: it has to be a volume of this drive.
    let mut with_orig = inline_version("photos", "orig", V1, b"orig");
    with_orig.fresh = true;
    disk.write_metadata(&ctx, "copies".to_string(), StoragePath::new("photos", "orig"), with_orig.clone()).await.unwrap();
    let error = disk.write_metadata(&ctx, "no-such-volume".to_string(), StoragePath::new("photos", "orig"), with_orig).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a fresh write cannot name an original volume the drive does not hold: {error:#}");

    // The multipart volume of the deployment is written to stable storage: an upload that has started must survive.
    let upload_volume = drive.storage.sys.multipart().to_string();
    let mut upload = inline_version(&upload_volume, "up", V1, b"upload");
    upload.fresh = true;
    disk.write_metadata(&ctx, String::new(), StoragePath::new(&upload_volume, "up"), upload).await.unwrap();
    assert!(drive.directory.join(format!("{upload_volume}/up/xl.meta")).is_file(), "the metadata of an upload is written where the multipart engine reads it");
}

#[tokio::test]
async fn a_corrupted_metadata_of_the_current_format_starts_a_new_one() {
    let drive = drive("broken-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // An xl.meta with the header of this format and unreadable content is replaced, not repaired.
    put_file(&drive.directory, "photos", "broken/xl.meta", b"XL2 1   \0\0\0\0garbage");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "broken"), inline_version("photos", "broken", V1, b"new")).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "broken", V1).await;
    assert_eq!((read.version_id.as_str(), read.size), (V1, 3), "a corrupted xl.meta starts a new one holding only the version that was written");

    // A metadata file of another format is not corrupted: it is simply no metadata, and the new object starts fresh.
    put_file(&drive.directory, "photos", "other/xl.meta", b"some other format entirely");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "other"), inline_version("photos", "other", V2, b"second")).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "other", V2).await;
    assert_eq!((read.version_id.as_str(), read.size), (V2, 6), "an unreadable metadata file is replaced by the version being written");

    // A write of metadata that fails for a reason other than a missing object says why instead of starting a new one.
    let error = disk.write_metadata(&ctx, String::new(), StoragePath::new("..", "obj"), inline_version("..", "obj", V1, b"x")).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let long = "x".repeat(256);
    let error = disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", &long), inline_version("photos", &long, V1, b"x")).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn a_delete_of_a_version_that_cannot_read_its_metadata_says_why() {
    let drive = drive("delete-why", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let plain = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() };

    // An empty xl.meta is the metadata of nothing: the current version misses a file, a named id misses a version.
    put_file(&drive.directory, "photos", "empty/xl.meta", b"");
    let error = disk.delete_version(&ctx, StoragePath::new("photos", "empty"), FileInfo::default(), DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "an empty metadata file is no version at all: {error:#}");
    let error = disk.delete_version(&ctx, StoragePath::new("photos", "empty"), FileInfo { version_id: V1.to_string(), ..Default::default() }, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");

    // A volume the drive does not hold: the read of the metadata fails for a reason that is not a missing file.
    let error = disk.delete_version(&ctx, StoragePath::new("no-such-volume", "obj"), FileInfo::default(), DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name ending in a slash is a directory: the delete of the object runs, not the delete of a version.
    std::fs::create_dir_all(drive.directory.join("photos/an-empty-dir")).unwrap();
    disk.delete_version(&ctx, StoragePath::new("photos", "an-empty-dir/"), FileInfo::default(), plain).await.unwrap();
    assert!(!drive.directory.join("photos/an-empty-dir").exists(), "a version delete of a name ending in a slash removes the directory");
}

#[tokio::test]
async fn a_delete_of_one_version_keeps_the_metadata_for_the_other_versions() {
    let drive = drive("delete-two", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let plain = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() };

    // Two versions of one object: one with its payload in a data directory, one inline.
    let kept = inline_version("photos", "obj", V1, b"kept");
    let moved = staged_version("photos", "obj", V2, DATA_DIR);
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), kept.clone()).await.unwrap();
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), moved.clone()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"payload".to_vec()).await.unwrap();

    // The version with a payload on disk: its data directory goes, the xl.meta stays for the version left behind.
    disk.delete_version(&ctx, StoragePath::new("photos", "obj"), moved, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert!(drive.directory.join("photos/obj/xl.meta").is_file(), "the metadata stays while another version is left");
    assert!(!drive.directory.join(format!("photos/obj/{DATA_DIR}")).exists(), "the data directory of the removed version is not left behind");
    let read = read_one(&disk, &ctx, "photos", "obj", V1).await;
    assert_eq!((read.version_id.as_str(), read.size), (V1, 4), "the version that was not asked for is still there");

    // The inline version names no data directory: removing it needs no trashing, and it is the last one.
    disk.delete_version(&ctx, StoragePath::new("photos", "obj"), kept, plain).await.unwrap();
    assert!(!drive.directory.join("photos/obj/xl.meta").exists(), "with no version left the object itself is removed");
}
