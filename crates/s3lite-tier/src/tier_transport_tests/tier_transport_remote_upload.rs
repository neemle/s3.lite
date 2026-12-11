use super::*;

#[tokio::test]
async fn a_remote_upload_and_an_s3_delete_preserve_missing_destination_errors() {
    let app = AppState::new();
    let missing_bucket = "<Error><Code>NoSuchBucket</Code></Error>";
    let transport = attach(
        &app,
        [
            reply(200, "<LocationConstraint>us-east-1</LocationConstraint>", &[]),
            reply(404, missing_bucket, &[]),
            reply(404, missing_bucket, &[]),
        ],
    );
    let remote = new_warm_backend_srv(&app.repl, remote_config(), "COLD").unwrap();
    let s3 = new_warm_backend_s3(&app.repl, config(), "COLD").unwrap();
    let upload = remote
        .put("album", Box::new(Cursor::new(b"cold")), 4)
        .await
        .unwrap_err();
    let delete = s3
        .remove_entries("album", RemoteVersionID::default())
        .await
        .unwrap_err();

    for error in [&upload, &delete] {
        assert_eq!(error.downcast_ref::<BucketNotFound>().unwrap().bucket, "bucket");
    }
    let calls = transport.calls.lock().unwrap();
    assert_eq!(calls[1].method, Method::PUT);
    assert_eq!(calls[2].method, Method::DELETE);
    assert_eq!(calls[2].uri.query(), None, "a versionless delete keeps the query empty");
}
