use super::*;

#[tokio::test]
async fn the_metadata_backup_of_a_rename_that_is_undone_comes_back() {
    let drive = drive("undo-backup", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // A rename that replaces an object keeps the metadata of the replaced version inside its own data directory.
    let replaced = staged_version("photos", "obj", "", DATA_DIR);
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "obj"), replaced).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();
    let fresh = inline_version("photos", "obj", "", b"fresh");
    disk.rename_data(&ctx, rename_within("photos", ".tmp/undo", "obj"), fresh, RenameOptions::default()).await.unwrap();
    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/xl.meta.bkp")).is_file(), "the replaced version waits in its backup");

    // Undoing the write of that rename: the version that replaced the object is removed and the backup becomes xl.meta.
    let written = read_one(&disk, &ctx, "photos", "obj", "").await;
    let undo = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions { undo_write: true, old_data_dir: DATA_DIR.to_string(), ..Default::default() } };
    disk.delete_version(&ctx, StoragePath::new("photos", "obj"), written, undo).await.unwrap();

    assert!(drive.directory.join("photos/obj/xl.meta").is_file(), "the undo puts a metadata file back");
    assert!(!drive.directory.join(format!("photos/obj/{DATA_DIR}/xl.meta.bkp")).exists(), "the backup is moved back, not copied");
    let read = read_one(&disk, &ctx, "photos", "obj", "").await;
    assert_eq!(read.data_dir, DATA_DIR, "the object that answers after the undo is the one that was replaced");
}

#[tokio::test]
async fn a_drive_refuses_to_stream_a_file_it_cannot_open() {
    let drive = drive("stream-refuse", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"abcdefgh".to_vec()).await.unwrap();
    std::fs::create_dir(drive.directory.join("photos/adir")).unwrap();
    std::os::unix::fs::symlink("loop", drive.directory.join("photos/loop")).unwrap();

    // A volume that names nothing is answered before the path of the stream is joined.
    let error = disk.read_file_stream(&ctx, StoragePath::new("..", "notes.txt"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name no file system can hold is refused before the file is opened.
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", &"x".repeat(256)), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // The answers of an open that failed are told apart: a missing file below a volume that is there, a path that
    // cannot be walked because one of its parents is a file, and an error of the file system that is neither.
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "gone.txt"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt/inner"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file refuses the access: {error:#}");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "loop"), 0, 4).await.err().unwrap();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::ELOOP),
        "a symbolic link pointing at itself is neither missing nor a wrong parent: {error:#}"
    );

    // A directory opens, but no range of it can be read: it is no regular file.
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "adir"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::IsNotRegular), "{error:#}");

    // A range that starts where the file starts is streamed without seeking it at all.
    let mut stream = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 0, 4).await.unwrap();
    let mut bytes = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut bytes).await.unwrap();
    assert_eq!(bytes, b"abcd", "a range from the start of the file streams its first bytes");
}

#[tokio::test]
async fn a_drive_that_keeps_direct_io_on_writes_a_big_file_in_aligned_blocks() {
    let drive = drive_odirect("odirect-write");
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    assert!(drive.storage.o_direct, "the drive probed direct I/O when it was opened");

    // A payload above the small block goes through the large aligned buffer of the pool and lands whole on disk.
    let payload: Vec<u8> = (0..70_000_usize).map(|index| (index % 251) as u8).collect();
    disk.write_all(&ctx, "photos".to_string(), "big.bin".to_string(), payload.clone()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "big.bin".to_string()).await.unwrap(), payload, "an aligned write lands every byte");
    assert_eq!(std::fs::metadata(drive.directory.join("photos/big.bin")).unwrap().len(), 70_000, "the file on disk has the size that was written");

    // A CreateFile that announces no size never pays for direct I/O: it makes an empty file the ordinary way.
    let mut nothing: &[u8] = b"";
    drive.storage.create_file(&ctx, "", &StoragePath::new("photos", "zero.bin"), SyncFileSource { size: 0, reader: &mut nothing }).await.unwrap();
    assert_eq!(std::fs::metadata(drive.directory.join("photos/zero.bin")).unwrap().len(), 0, "an announced size of zero writes nothing");

    // A body that breaks in the middle of an aligned upload is answered by the error of the reader itself.
    let mut broken = BrokenReader;
    let error = drive.storage.create_file(&ctx, "", &StoragePath::new("photos", "cut.bin"), SyncFileSource { size: 10, reader: &mut broken }).await.unwrap_err();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::EIO),
        "the aligned copy reports the failure of the body: {error:#}"
    );
}

#[tokio::test]
async fn a_refused_create_file_leaves_no_directory_behind_in_the_temporary_volume() {
    let drive = drive("create-refuse", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // A volume that names nothing is answered before the file of the new object is joined.
    let mut body: &[u8] = b"x";
    let error = disk.create_file(&ctx, String::new(), StoragePath::new("..", "late.txt"), FileSource { size: 1, reader: &mut body }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name no file system can hold is refused before anything is opened.
    let mut body: &[u8] = b"x";
    let error = disk.create_file(&ctx, String::new(), StoragePath::new("photos", &"y".repeat(256)), FileSource { size: 1, reader: &mut body }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A body shorter than the announced size is refused; when the volume is the temporary one, the directories the
    // refused write made are taken away with it.
    let mut short: &[u8] = b"abc";
    let error = disk.create_file(&ctx, String::new(), StoragePath::new(".s3lite.sys/tmp", "upload/deep.txt"), FileSource { size: 10, reader: &mut short }).await.unwrap_err();
    assert!(is(&error, StorageError::LessData), "{error:#}");
    assert!(!drive.directory.join(".s3lite.sys/tmp/upload").exists(), "the directory the refused upload made is gone");

    // A reader that breaks in the middle of an upload is answered by the error of the reader itself.
    let mut broken = BrokenReader;
    let error = drive.storage.create_file(&ctx, "", &StoragePath::new("photos", "broken.txt"), SyncFileSource { size: 10, reader: &mut broken }).await.unwrap_err();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::EIO),
        "the failure of the body passes through: {error:#}"
    );
}

#[tokio::test]
async fn the_staged_metadata_of_a_refused_write_is_removed_from_the_temporary_volume() {
    let drive = drive("meta-stage", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"not a directory".to_vec()).await.unwrap();

    let staged = drive.directory.join(".s3lite.sys/tmp");
    let left = |staged: &std::path::Path| std::fs::read_dir(staged).map(|entries| entries.count()).unwrap_or(0);

    // A volume that names nothing is answered before the metadata is staged.
    let error = drive.storage.write_all_meta(&ctx, "..", "obj/xl.meta", WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name no file system can hold is answered before the temporary file is made.
    let error = drive.storage.write_all_meta(&ctx, "photos", &"z".repeat(256), WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // The staged file is written, but it cannot be linked below a file: the staged file is removed again.
    let before = left(&staged);
    let error = drive.storage.write_all_meta(&ctx, "photos", "notes.txt/inner/xl.meta", WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file refuses the link: {error:#}");
    assert_eq!(left(&staged), before, "nothing of the refused write is left in the temporary volume");
}

#[tokio::test]
async fn a_whole_file_write_is_refused_for_a_call_that_is_over_and_for_a_volume_that_names_nothing() {
    let drive = drive("whole-write", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = drive.storage.write_whole_file(&canceled, "photos", "one.txt", WriteSpec { data: b"a", sync: false, skip_parent: "" }).await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "a call that is over writes nothing: {error:#}");

    let error = drive.storage.write_whole_file(&ctx, "..", "one.txt", WriteSpec { data: b"a", sync: false, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume that names nothing is answered the same way by the public write of a whole file.
    let error = disk.write_all(&ctx, "..".to_string(), "one.txt".to_string(), b"a".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A whole-file write that asks for no sync is refused the same way when a parent of the name is a file.
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"first".to_vec()).await.unwrap();
    let error = drive.storage.write_whole_file(&ctx, "photos", "notes.txt/inner", WriteSpec { data: b"a", sync: false, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file cannot hold the file: {error:#}");

    // A drive whose temporary volume directory is gone cannot stage metadata at all: the write of the staged file
    // names the missing directory and nothing is left behind.
    std::fs::remove_dir_all(drive.directory.join(".s3lite.sys/tmp")).unwrap();
    let error = drive.storage.write_all_meta(&ctx, "photos", "obj/xl.meta", WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::ENOENT),
        "the staging of the metadata names the missing temporary directory: {error:#}"
    );
}

#[tokio::test]
async fn the_first_metadata_of_an_upload_is_written_with_the_drive_as_its_topmost_parent() {
    let drive = drive("fresh-multipart", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    // The first metadata of an upload names no parent to skip, so the drive itself is the topmost directory the write
    // may create in. The metadata is bigger than the direct-I/O size, so the write goes through the direct-write path
    // of the drive, which here copies the ordinary way because this host keeps direct I/O off.
    let mut version = inline_version(".s3lite.sys/multipart", "upload/obj", V1, b"hello");
    version.metadata = (0..40).map(|index| (format!("key-{index}"), "v".repeat(200))).collect();
    version.fresh = true;
    disk.write_metadata(&ctx, String::new(), StoragePath::new(".s3lite.sys/multipart", "upload/obj"), version).await.unwrap();

    let on_disk = std::fs::read(drive.directory.join(".s3lite.sys/multipart/upload/obj/xl.meta")).unwrap();
    assert!(on_disk.len() > 4096, "the metadata of the upload is big enough for the aligned write: {}", on_disk.len());
    let read = disk.read_xl(&ctx, ".s3lite.sys/multipart".to_string(), "upload/obj".to_string(), true).await.unwrap();
    assert_eq!(read.buf.unwrap(), on_disk, "the upload of the multipart volume reads back byte for byte, inline payload included");
    let stripped = disk.read_xl(&ctx, ".s3lite.sys/multipart".to_string(), "upload/obj".to_string(), false).await.unwrap();
    assert!(stripped.buf.unwrap().len() < on_disk.len(), "the same read without the payload answers the metadata alone");
}

#[tokio::test]
async fn a_drive_that_writes_its_own_format_remembers_it_without_reading_the_disk_again() {
    let drive = drive("format-cache", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    let rewritten = br#"{"version":"1","format":"xl","id":"d","xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"CRCMOD"}}"#;

    disk.write_all(&ctx, ".s3lite.sys".to_string(), "format.json".to_string(), rewritten.to_vec()).await.unwrap();

    assert_eq!(drive.storage.r_lock().format_data, rewritten.to_vec(), "the drive keeps the format it was given");
    assert_eq!(disk.read_all(&ctx, ".s3lite.sys".to_string(), "format.json".to_string()).await.unwrap(), rewritten.to_vec(), "a read of the format answers what the drive remembers");
    assert_eq!(std::fs::read(drive.directory.join(".s3lite.sys/format.json")).unwrap(), rewritten.to_vec(), "and the file on disk holds it as well");

    // Another file of the system bucket is no format: it is written like any other file and changes nothing cached.
    let policy = br#"{"Version":"2012-10-17"}"#;
    disk.write_all(&ctx, ".s3lite.sys".to_string(), "buckets/photos/policy.json".to_string(), policy.to_vec()).await.unwrap();
    assert_eq!(std::fs::read(drive.directory.join(".s3lite.sys/buckets/photos/policy.json")).unwrap(), policy.to_vec(), "the file of the system bucket lands where it was named");
    assert_eq!(drive.storage.r_lock().format_data, rewritten.to_vec(), "a write below the system bucket is never taken for the format of the drive");
}

#[tokio::test]
async fn a_refused_append_names_the_volume_the_name_or_the_parent_that_is_in_the_way() {
    let drive = drive("append-refuse", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"first".to_vec()).await.unwrap();

    let error = disk.append_file(&ctx, "..".to_string(), "notes.txt".to_string(), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    let error = disk.append_file(&ctx, "photos".to_string(), "x".repeat(256), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    let error = disk.append_file(&ctx, "photos".to_string(), "notes.txt/inner".to_string(), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file cannot hold the appended file: {error:#}");
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "notes.txt".to_string()).await.unwrap(), b"first".to_vec(), "the file that was in the way kept its content");

    // A volume that was made and whose directory was then removed: the append asks the file system about the volume
    // before it opens anything, and the answer is that the volume is gone.
    disk.make_vol(&ctx, "gone".to_string()).await.unwrap();
    std::fs::remove_dir_all(drive.directory.join("gone")).unwrap();
    let error = disk.append_file(&ctx, "gone".to_string(), "notes.txt".to_string(), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "an append to a volume whose directory is gone names the volume: {error:#}");
}
