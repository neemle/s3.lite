use super::*;

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_target_that_will_not_start_an_upload_writes_no_part() {
    let h = pull_run(pull_definition());
    *h.store.upload_error.lock().unwrap() = true;
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", object_body("defghi"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(h.store.uploads.lock().unwrap().len(), 1, "the copy asked the target for one upload");
    assert!(h.store.parts.lock().unwrap().is_empty(), "no part is written for an upload the target refused");
    assert!(h.store.aborted.lock().unwrap().is_empty(), "an upload that never started is not aborted");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version whose upload was refused failed: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_target_that_will_not_close_the_upload_leaves_it_aborted() {
    let h = pull_run(pull_definition());
    *h.store.complete_error.lock().unwrap() = true;
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", object_body("defghi"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(h.store.completed.lock().unwrap().len(), 1, "the copy asked the target to close the upload once");
    assert_eq!(*h.store.aborted.lock().unwrap(), vec!["upload-of-big.bin".to_string()], "the upload that could not be closed is cleaned up");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version whose completion failed is a failure: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
pub(super) async fn a_marker_the_source_did_not_number_is_authorized_as_the_null_version() {
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() });
    let h = pull_run_with(pull_definition(), policies.clone());
    h.far.only("GET", "versions=", versions_listing("<DeleteMarker><Key>a.txt</Key><IsLatest>true</IsLatest><LastModified>2023-11-14T22:13:20.000Z</LastModified></DeleteMarker>"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a marker the source reported without a version ID is still replicated");

    let deletes = h.store.delete_options.lock().unwrap();
    assert_eq!(deletes.len(), 1, "the marker is written here once");
    assert_eq!(deletes[0].2.version_id, "", "the write carries the version ID the source reported, which is none");
    let asked = policies.asked_versions.read().clone();
    assert!(!asked.is_empty(), "the marker write is authorized before it happens: {:?}", asked);
    assert!(asked.iter().all(|(_, version)| version.as_deref() == Some(&[NULL_VERSION_ID.to_string()][..])), "a marker with no version ID of its own is authorized as the null version of the key: {asked:?}");
    assert_eq!(h.run.progress.read().delete_markers, 1, "the marker is counted as a marker");
}
