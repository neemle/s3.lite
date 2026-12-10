use super::*;

#[tokio::test]
async fn an_empty_upload_refused_by_the_read_precondition_never_opens_a_reader() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    lifecycle_policy::install(&set, None);
    let empty_etag = "d41d8cd98f00b204e9800998ecf8427e";
    let body = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"")))),
        hash::Options {
            size: 0,
            actual_size: 0,
            md5_hex: empty_etag.into(),
            ..Default::default()
        },
    )
    .unwrap();
    let object = ObjectRef::new("reports", "empty.csv");
    let written = set
        .put_object(object.bucket, object.object, &mut new_put_obj_reader(Arc::new(body)), ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(written.size, 0, "an object of no bytes");

    let denied = ObjectOptions {
        check_precond_fn: Some(Arc::new(move |info| Box::pin(async move { info.e_tag == empty_etag }))),
        ..Default::default()
    };
    let error = match set.get_object_n_info(object, None, &::http::HeaderMap::new(), denied).await {
        Ok(_) => panic!("the precondition must refuse the read"),
        Err(error) => error,
    };

    assert!(error.downcast_ref::<PreConditionFailed>().is_some(), "a zero byte object is refused by its precondition before any reader is built: {error:#}");
}
