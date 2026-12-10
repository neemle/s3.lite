use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_metadata_changes_user_metadata_of_one_version() {
    let test_drive = drive("updmeta").await;
    let test_new_v4 = Uuid::new_v4().to_string();
    let mut file_info = version("obj", &test_new_v4, 1_700_000_100);
    write(&test_drive, "obj", file_info.clone()).await;
    file_info.metadata.insert("x-amz-meta-color".to_string(), "blue".to_string());
    test_drive.api()
        .update_metadata(
            &ctx(),
            StoragePath::new(BUCKET, "obj"),
            file_info,
            UpdateMetadataOpts::default(),
        )
        .await
        .unwrap();
    let got = read(&test_drive, "obj", &test_new_v4).await.unwrap();
    assert_eq!(got.metadata.get("x-amz-meta-color").map(String::as_str), Some("blue"));
    assert_eq!(got.size, 1000, "the rest of the version is untouched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rename_data_commits_a_staged_object_and_replaces_the_old_data_dir() {
    let test_drive = drive("renamedata").await;
    let bytes1 = vec![1u8; 1000];
    let bytes2 = vec![2u8; 1000];

    let fi1 = version("obj", "", 1_700_000_100);
    stage_part(&test_drive, "stage-1", &fi1.data_dir, &bytes1).await;
    test_drive.api()
        .rename_data(&ctx(), staged_move("stage-1"), fi1.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_part_on_disk(&test_drive, &fi1, &bytes1);
    assert!(test_drive.path("bucket-a/obj/xl.meta").is_file());
    assert!(
        !test_drive.path(".s3lite.sys/tmp/stage-1").exists(),
        "the staging directory is consumed"
    );

    // Overwrite of the null version with a new data dir: the old data is replaced.
    let fi2 = version("obj", "", 1_700_000_200);
    stage_part(&test_drive, "stage-2", &fi2.data_dir, &bytes2).await;
    let response = test_drive
        .api()
        .rename_data(&ctx(), staged_move("stage-2"), fi2.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(
        response.old_data_dir, fi1.data_dir,
        "the response names the data dir that was replaced"
    );
    assert_part_on_disk(&test_drive, &fi2, &bytes2);
    assert_eq!(read(&test_drive, "obj", "").await.unwrap().data_dir, fi2.data_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_the_staged_metadata_before_commit_preserves_the_committed_version() {
    use std::sync::Arc;
    use s3lite_admin_types as admin_types;

    let host = TestEnv::new();
    let drive = open_drive_on(&host, "missing-staged-meta");
    drive.api().make_vol(&ctx(), BUCKET.into()).await.unwrap();
    let id = Uuid::new_v4().to_string();
    write(&drive, "obj", version("obj", &id, 1_700_000_100)).await;
    let committed_path = drive.path("bucket-a/obj/xl.meta");
    let committed = std::fs::read(&committed_path).unwrap();
    let staged = drive.path(".s3lite.sys/tmp/stage-lost/xl.meta");
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    let remove_stage = Arc::new(move |event: &admin_types::TraceInfo| {
        if event.func_name == "os.OpenFileW" && staged.to_str() == Some(event.path.as_str()) {
            std::fs::remove_file(&staged).unwrap();
        }
        false
    });
    host.bus.subscribe(admin_types::TRACE_OS, sender, done.token().clone(), Some(remove_stage)).unwrap();
    let mut replacement = version("obj", &id, 1_700_000_200);
    replacement.data_dir.clear();
    replacement.data = Some(vec![42; 1000]);
    replacement.set_inline_data();
    let error = drive.api().rename_data(&ctx(), staged_move("stage-lost"), replacement, RenameOptions::default())
        .await.unwrap_err();
    assert!(is_storage_err(&error, &SE::CommitMetaMissing), "{error:#}");
    assert_eq!(std::fs::read(committed_path).unwrap(), committed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_metadata_over_a_corrupt_xl_meta_starts_a_fresh_one() {
    // Pinned: an xl.meta that fails to load is replaced, not repaired: the versions it held are gone.
    let test_drive = drive("corruptwrite").await;
    let test_new_v4 = Uuid::new_v4().to_string();
    write(&test_drive, "obj", version("obj", &test_new_v4, 1_700_000_100)).await;
    std::fs::write(test_drive.path("bucket-a/obj/xl.meta"), b"XL2 \x01\x00garbage garbage garbage").unwrap();

    let second_version_id = Uuid::new_v4().to_string();
    write(&test_drive, "obj", version("obj", &second_version_id, 1_700_000_200)).await;
    assert_eq!(read(&test_drive, "obj", "").await.unwrap().num_versions, 1);
    let error = read(&test_drive, "obj", &test_new_v4).await.unwrap_err();
    assert!(
        is_storage_err(&error, &SE::FileVersionNotFound),
        "the old version is lost: {error:#}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_corrupt_xl_meta_is_an_error_not_a_panic() {
    let test_drive = drive("corruptread").await;
    write(&test_drive, "obj", version("obj", &Uuid::new_v4().to_string(), 1_700_000_100)).await;
    let good = std::fs::read(test_drive.path("bucket-a/obj/xl.meta")).unwrap();
    for cut in (0..good.len()).step_by(7) {
        std::fs::write(test_drive.path("bucket-a/obj/xl.meta"), &good[..cut]).unwrap();
        let panic_result = s3lite_testkit::catch_panic(|| {
            tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(read(&test_drive, "obj", "")))
        });
        let panic_result = panic_result.unwrap_or_else(|error| panic!("ReadVersion panicked on a {cut}-byte prefix: {error}"));
        assert!(
            panic_result.is_err(),
            "a truncated xl.meta ({cut} of {} bytes) is not a valid version",
            good.len()
        );
    }
}
