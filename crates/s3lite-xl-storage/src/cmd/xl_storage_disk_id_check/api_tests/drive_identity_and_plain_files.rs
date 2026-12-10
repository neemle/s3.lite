use super::*;

#[tokio::test]
async fn a_formatted_drive_answers_for_itself_and_for_its_place_in_the_layout() {
    let drive = drive("identity", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    assert_eq!(disk.string(), drive.directory.to_str().unwrap(), "the drive is named by its directory");
    assert!(disk.is_local(), "a drive of this node");
    assert_eq!(disk.hostname(), "", "a path endpoint names no host");
    assert_eq!(disk.endpoint().url.path, drive.directory.to_str().unwrap());
    assert_eq!(disk.get_disk_loc(), (0, 0, 0), "the endpoint says where the drive sits");
    assert_eq!(disk.get_disk_id().unwrap(), DISK_ID);
    assert!(disk.is_online(), "the remembered ID is the one format.json holds");
    assert_eq!(disk.last_conn(), Timestamp::default(), "a local drive never reconnected");
    assert!(disk.healing().is_none(), "a drive that was never replaced heals nothing");
    assert_eq!(disk.waiting_calls(), 0, "no call is on the drive right now");
    assert!(Arc::clone(&disk).as_any_arc().is_some_and(|any| any.is::<XlStorageDiskIDCheck>()));

    disk.close().unwrap();
    assert!(disk.disk_ctx.is_cancelled(), "closing the drive ends its own context");
}

#[tokio::test]
async fn a_drive_that_is_not_formatted_is_not_online_although_it_still_answers() {
    let drive = drive("unformatted", false);
    let disk = drive.disk.clone();

    let error = disk.get_disk_id().unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
    assert!(!disk.is_online(), "without format.json the drive is not a member of a set");

    // The wrapper lets calls through while it remembers no ID: the server is still bringing the drive up.
    disk.make_vol(&Ctx::background(), "photos".to_string()).await.unwrap();
    assert_eq!(disk.stat_vol(&Ctx::background(), "photos".to_string()).await.unwrap().name, "photos");
}

#[tokio::test]
async fn a_drive_that_was_replaced_is_refused_until_it_is_named_again() {
    let drive = drive("replaced", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    // A call that names the disk ID it expects is refused when the drive reports another one.
    let mut sink = tokio::io::BufWriter::new(Vec::new());
    let error = disk
        .walk_dir(&ctx, WalkDirOptions { bucket: "photos".to_string(), disk_id: "some-other-disk".to_string(), ..Default::default() }, &mut sink)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("does not match"), "{error:#}");

    // A drive whose format.json no longer holds the remembered ID is gone for this wrapper.
    disk.set_disk_id("a-disk-that-is-not-here");
    assert!(!disk.is_online());
    let error = disk.make_vol(&ctx, "photos".to_string()).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");
    let error = disk.walk_dir(&ctx, WalkDirOptions::default(), &mut sink).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");

    // Naming the drive again makes it usable: nothing else has to change.
    disk.set_disk_id(DISK_ID);
    assert!(disk.is_online());
    disk.walk_dir(&ctx, WalkDirOptions { bucket: "photos".to_string(), ..Default::default() }, &mut sink).await.unwrap();
    assert_eq!(std::str::from_utf8(sink.get_ref()).unwrap(), "photos|\n");
}

#[tokio::test]
async fn a_canceled_call_is_refused_before_the_drive_is_asked() {
    let drive = drive("canceled", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let canceled = Ctx::background().child();
    canceled.cancel();

    assert!(disk.disk_info(&canceled, DiskInfoOptions::default()).await.unwrap_err().to_string().contains("canceled"));
    assert!(disk.make_vol(&canceled, "photos".to_string()).await.unwrap_err().to_string().contains("canceled"));
    assert!(disk.list_vols(&canceled).await.unwrap_err().to_string().contains("canceled"));

    // DeleteVersions answers for every version it was given, since none of them was deleted.
    let versions = vec![
        s3lite_types::cmd::FileInfoVersions { name: "one".to_string(), ..Default::default() },
        s3lite_types::cmd::FileInfoVersions { name: "two".to_string(), ..Default::default() },
    ];
    let errors = disk.delete_versions(&canceled, "photos".to_string(), versions.clone(), Default::default()).await;
    assert_eq!(errors.len(), 2, "one answer per version");
    assert!(errors.iter().all(|error| error.as_ref().is_some_and(|error| error.to_string().contains("canceled"))));

    // The scanner closes the updates channel it was handed before reporting the cancellation.
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let cache = disk
        .ns_scanner(&canceled, Default::default(), NSScannerOpts { updates: Some(sender), scan_mode: crate::admin_types::HEAL_NORMAL_SCAN, should_sleep: Box::new(|| false) })
        .await
        .unwrap_err();
    assert!(cache.to_string().contains("canceled"), "{cache:#}");
    assert!(receiver.recv().await.is_none(), "the channel of a refused scan is closed");
}

#[tokio::test]
async fn the_volumes_of_a_drive_are_made_listed_stat_and_removed() {
    let drive = drive("volumes", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let error = disk.make_vol(&ctx, "photos".to_string()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeExists), "{error:#}");
    let error = disk.make_vol(&ctx, "ab".to_string()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::typed_errors::RequestError::InvalidArgument), "{error:#}");

    // A bulk make tolerates the volumes that are already there.
    disk.make_vol_bulk(&ctx, vec!["photos".to_string(), "movies".to_string()]).await.unwrap();
    std::fs::write(drive.directory.join("loose-file"), b"x").unwrap();
    std::fs::create_dir(drive.directory.join("ab")).unwrap();
    let listed = disk.list_vols(&ctx).await.unwrap();
    let names: Vec<&str> = listed.iter().map(|volume| volume.name.as_str()).collect();
    assert!(names.contains(&"photos") && names.contains(&"movies"), "{names:?}");
    assert!(names.contains(&".s3lite.sys"), "the drive lists every directory that can name a volume, its own system directory included");
    assert!(!names.contains(&"ab"), "a name shorter than three characters is not a volume");
    assert!(!names.contains(&"loose-file"), "a file in the root of the drive is not a volume");

    assert_eq!(disk.stat_vol(&ctx, "movies".to_string()).await.unwrap().name, "movies");
    let error = disk.stat_vol(&ctx, "nowhere".to_string()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume that holds an object is not empty; forcing it takes the whole tree.
    disk.write_all(&ctx, "movies".to_string(), "one/xl.meta".to_string(), b"meta".to_vec()).await.unwrap();
    let error = disk.delete_vol(&ctx, "movies".to_string(), false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotEmpty), "{error:#}");
    disk.delete_vol(&ctx, "movies".to_string(), true).await.unwrap();
    assert!(is(&disk.stat_vol(&ctx, "movies".to_string()).await.unwrap_err(), StorageError::VolumeNotFound));
    assert!(!drive.directory.join("movies").exists(), "the tree of a forced delete is gone");
}

#[tokio::test]
async fn an_object_written_through_the_wrapper_is_read_back_as_metadata_and_as_raw_bytes() {
    let drive = drive("metadata", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "a/b.txt", V1, b"hello");
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "a/b.txt"), version.clone()).await.unwrap();

    let read = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "a/b.txt"), ..Default::default() }, ReadOptions::default()).await.unwrap();
    assert_eq!(read.name, "a/b.txt");
    assert_eq!(read.size, 5);
    assert_eq!(read.version_id, V1);

    let raw = disk.read_xl(&ctx, "photos".to_string(), "a/b.txt".to_string(), false).await.unwrap();
    let meta_only = raw.buf.clone().unwrap();
    let whole = disk.read_all(&ctx, "photos".to_string(), "a/b.txt/xl.meta".to_string()).await.unwrap();
    assert!(meta_only.len() < whole.len(), "a raw read without the data stops before the inline payload");
    assert_eq!(&whole[..meta_only.len()], meta_only.as_slice(), "what it stops at is the head of xl.meta");
    assert!(whole.ends_with(b"hello"), "the payload of an inline version is written at the end of xl.meta");
    let with_data = disk.read_xl(&ctx, "photos".to_string(), "a/b.txt".to_string(), true).await.unwrap().buf.unwrap();
    assert_eq!(with_data, whole, "asking for the data reads the whole file");

    // The listing of the object directory and a stat of one of its files.
    let entries = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "a/b.txt"), -1).await.unwrap();
    assert_eq!(entries, vec!["xl.meta".to_string()]);
    let stats = disk.stat_info_file(&ctx, "photos".to_string(), "a/b.txt/xl.meta".to_string(), false).await.unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].name, "a/b.txt/xl.meta");
    assert_eq!(stats[0].size, whole.len() as i64, "the stat names the size of the file on disk");
    assert!(!stats[0].dir);

    // A version that is not there is named as such when the caller asks for a version.
    let error = disk
        .read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "a/b.txt"), version_id: V2.to_string(), ..Default::default() }, ReadOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");
}

#[tokio::test]
async fn a_drive_reads_and_writes_a_plain_file_of_a_bucket() {
    let drive = drive("files", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"abcdefgh".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "dir/file".to_string(), b"x".to_vec()).await.unwrap();

    // ReadFile fills a slice of the caller from an offset of the file.
    let mut head = [0u8; 4];
    assert_eq!(disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap(), 4);
    assert_eq!(&head, b"abcd");
    let mut tail = [0u8; 4];
    assert_eq!(disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: 4, buf: &mut tail }, None).await.unwrap(), 4);
    assert_eq!(&tail, b"efgh");

    // The three refusals of ReadFile: a negative offset, a slice that starts past the end, and a directory.
    let error = disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: -1, buf: &mut head }, None).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a negative offset is a bad request: {error:#}");
    let error = disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: 8, buf: &mut head }, None).await.unwrap_err();
    assert!(error.to_string().contains("end of file"), "nothing can be read past the end of the file: {error:#}");
    let error = disk.read_file(&ctx, StoragePath::new("photos", "dir"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::IsNotRegular), "a directory is not a file: {error:#}");

    // AppendFile adds to a file, and creates the file and its directories when they are not there.
    disk.append_file(&ctx, "photos".to_string(), "notes.txt".to_string(), b"ij".to_vec()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "notes.txt".to_string()).await.unwrap(), b"abcdefghij".to_vec());
    disk.append_file(&ctx, "photos".to_string(), "new/log".to_string(), b"first".to_vec()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "new/log".to_string()).await.unwrap(), b"first".to_vec());

    // CreateFile writes exactly the announced size of a reader and never replaces a file that is already there.
    let mut body: &[u8] = b"created";
    disk.create_file(&ctx, String::new(), StoragePath::new("photos", "made.txt"), FileSource { size: 7, reader: &mut body }).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "made.txt".to_string()).await.unwrap(), b"created".to_vec());
    let mut again: &[u8] = b"created";
    assert!(disk.create_file(&ctx, String::new(), StoragePath::new("photos", "made.txt"), FileSource { size: 7, reader: &mut again }).await.is_err(), "CreateFile does not overwrite");
    let mut other: &[u8] = b"x";
    let error = disk.create_file(&ctx, "nowhere".to_string(), StoragePath::new("photos", "late.txt"), FileSource { size: 1, reader: &mut other }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the original volume of the request is checked first: {error:#}");

    // ReadFileStream: the whole file, one range, and the two refusals of the range.
    let mut whole = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 0, -1).await.unwrap();
    let mut all = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut whole, &mut all).await.unwrap();
    assert_eq!(all, b"abcdefghij".to_vec(), "a negative length reads the file to its end");
    let mut ranged = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 3, 4).await.unwrap();
    let mut piece = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut ranged, &mut piece).await.unwrap();
    assert_eq!(piece, b"defg".to_vec(), "a range starts at its offset and stops at its length");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), -1, 4).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 6, 100).await.err().unwrap();
    assert!(is(&error, StorageError::FileCorrupt), "a range the file cannot satisfy: {error:#}");
}
