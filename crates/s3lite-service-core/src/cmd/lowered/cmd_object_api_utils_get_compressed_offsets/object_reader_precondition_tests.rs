use super::*;
use crate::cmd::AppState;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo, PreConditionFailed};
use std::io::Cursor;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn a_failed_object_read_precondition_releases_the_reader_resources() {
    let object = ObjectInfo {
        e_tag: "same-etag".into(),
        size: 4,
        ..Default::default()
    };
    let options = ObjectOptions {
        check_precond_fn: Some(Arc::new(|object| Box::pin(async move { object.e_tag == "same-etag" }))),
        ..Default::default()
    };
    let freed = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let cleanups = ["read lock", "object stream"].map(|resource| {
        let freed = freed.clone();
        Box::new(move || freed.lock().push(resource)) as Box<dyn FnOnce() + Send>
    });
    let error = new_get_object_reader_from_reader(
        Box::new(Cursor::new(b"data")),
        object.clone(),
        &options,
        cleanups.into(),
    )
    .await
    .err()
    .unwrap();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&error).is_some());
    assert_eq!(*freed.lock(), ["object stream", "read lock"]);

    let app = AppState::new();
    let headers = ::http::HeaderMap::new();
    let error = new_get_object_reader(app.host_ports(), None, object, &options, &headers)
        .await
        .err()
        .unwrap();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&error).is_some());
}

#[tokio::test]
async fn an_unencrypted_part_read_uses_the_requested_parts_position() {
    let app = AppState::new();
    let object = ObjectInfo {
        size: 10,
        parts: vec![
            ObjectPartInfo {
                number: 1,
                size: 6,
                actual_size: 6,
                ..Default::default()
            },
            ObjectPartInfo {
                number: 2,
                size: 4,
                actual_size: 4,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let options = ObjectOptions {
        part_number: 2,
        ..Default::default()
    };
    let headers = ::http::HeaderMap::new();
    let (mut wrap, offset, length) = new_get_object_reader(app.host_ports(), None, object, &options, &headers)
        .await
        .unwrap();
    assert_eq!((offset, length), (6, 4));
    let mut output = Vec::new();
    let mut part = wrap(Box::new(Cursor::new(b"part")), &headers, Vec::new())
        .await
        .unwrap();
    part.reader.read_to_end(&mut output).await.unwrap();
    assert_eq!(output, b"part");
}

#[tokio::test]
async fn satisfied_etags_allow_both_object_reader_entry_points_to_return_the_body() {
    let app = AppState::new();
    let headers = ::http::HeaderMap::new();
    let object = ObjectInfo { size: 4, e_tag: "stored-etag".into(), ..Default::default() };
    let options = ObjectOptions {
        check_precond_fn: Some(Arc::new(|obj| Box::pin(async move { obj.e_tag != "stored-etag" }))),
        ..Default::default()
    };
    let stream = || Box::new(Cursor::new(b"data"));
    let mut direct = new_get_object_reader_from_reader(stream(), object.clone(), &options, Vec::new()).await.unwrap();
    let (mut attach, offset, length) = new_get_object_reader(app.host_ports(), None, object, &options, &headers).await.unwrap();
    assert_eq!((offset, length), (0, 4));
    let mut planned = attach(stream(), &headers, Vec::new()).await.unwrap();
    for reader in [&mut direct, &mut planned] {
        let mut data = Vec::new();
        reader.reader.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, b"data");
    }
}

#[tokio::test]
async fn a_range_after_the_end_of_a_plain_or_compressed_object_is_refused() {
    use s3lite_types::cmd::InvalidRange;
    use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};

    let app = AppState::new();
    let plain = ObjectInfo { size: 64, ..Default::default() };
    let compressed = ObjectInfo {
        size: 20,
        actual_size: Some(64),
        user_defined: std::collections::HashMap::from([(
            format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into(),
        )]),
        ..Default::default()
    };
    for object in [plain, compressed] {
        let range = s3lite_types::cmd::HTTPRangeSpec { start: 100, end: 120, ..Default::default() };
        let error = new_get_object_reader(app.host_ports(), Some(range), object, &ObjectOptions::default(), &::http::HeaderMap::new())
            .await.err().unwrap();
        assert!(s3lite_errkit::find::<_, InvalidRange>(&error).is_some(), "{error}");
    }
}
