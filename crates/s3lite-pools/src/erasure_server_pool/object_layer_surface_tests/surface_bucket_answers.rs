use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_answers_for_the_buckets_of_the_node_and_the_names_they_hold() {
    let (pools, _) = writable_pools(1, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let listed = layer.list_buckets(&ctx, BucketOptions::default()).await.unwrap();
    assert_eq!(listed.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), [WRITABLE_BUCKET], "the surface lists the bucket the drives hold");

    layer.make_bucket(&ctx, MADE_BUCKET, MakeBucketOptions::default()).await.unwrap();
    let made = layer.get_bucket_info(&ctx, MADE_BUCKET, BucketOptions::default()).await.unwrap();
    assert_eq!(made.name, MADE_BUCKET, "a bucket made through the surface is the bucket the node answers for");

    let written = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), body_of(WRITABLE_BYTES), ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!((written.bucket.as_str(), written.name.as_str()), (WRITABLE_BUCKET, SURFACE_OBJECT));

    let page = layer
        .list_objects(&ctx, ListObjectsArgs { bucket: WRITABLE_BUCKET, prefix: "archive/", marker: "", delimiter: "", max_keys: 100 })
        .await
        .unwrap();
    assert_eq!(page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT], "the v1 listing answers the name the surface wrote");

    let page = layer
        .list_objects_v2(
            &ctx,
            ListObjectsV2Args { bucket: WRITABLE_BUCKET, prefix: "", continuation_token: "", delimiter: "", max_keys: 100, fetch_owner: false, start_after: "" },
        )
        .await
        .unwrap();
    assert_eq!(page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT], "the v2 listing answers the same name");
    assert!(page.prefixes.is_empty(), "without a delimiter nothing is grouped");

    let page = layer
        .list_objects_v2(
            &ctx,
            ListObjectsV2Args { bucket: WRITABLE_BUCKET, prefix: "", continuation_token: "", delimiter: "/", max_keys: 100, fetch_owner: false, start_after: "" },
        )
        .await
        .unwrap();
    assert!(page.objects.is_empty(), "a delimiter moves the name under its prefix instead of answering it");
    assert_eq!(page.prefixes, ["archive/".to_string()], "the delimiter groups the key of that name under one prefix");

    let page = layer
        .list_object_versions(&ctx, ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix: "archive/", marker: "", version_marker: "", delimiter: "", max_keys: 100 })
        .await
        .unwrap();
    assert_eq!(page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT], "the versions listing answers the one version of that name");

    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
    layer.walk(&ctx, BucketPrefix::new(WRITABLE_BUCKET, "archive/"), out, WalkOptions::default()).await.expect("the walk of one prefix ends well");
    let items = tokio::time::timeout(std::time::Duration::from_secs(20), async move {
        let mut items = Vec::new();
        while let Some(item) = received.recv().await {
            items.push(item);
        }
        items
    })
    .await
    .expect("a walk closes the results of its caller once it ends");
    assert_eq!(walked_names(&items), [SURFACE_OBJECT], "the walk streams the name under the prefix it was given");

    layer.delete_bucket(&ctx, MADE_BUCKET, DeleteBucketOptions::default()).await.unwrap();
    let gone = layer.get_bucket_info(&ctx, MADE_BUCKET, BucketOptions::default()).await.unwrap_err();
    assert!(is_err_bucket_not_found(&gone), "the bucket the surface made is gone once the surface removes it: {gone:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_writes_reads_copies_tags_and_deletes_one_name() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let written = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), body_of(WRITABLE_BYTES), ObjectOptions::default())
        .await
        .unwrap();
    let info = layer.get_object_info(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!((info.size, info.e_tag.as_str()), (WRITABLE_BYTES.len() as i64, written.e_tag.as_str()), "the info the surface answers is the write it made");

    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = ObjectLayer::get_object_n_info(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), request, ObjectOptions::default())
        .await
        .unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    assert_eq!(bytes, WRITABLE_BYTES, "the surface reads back the bytes it wrote");

    let spec = |dst: &'static str| CopySpec {
        src_bucket: WRITABLE_BUCKET,
        src_object: SURFACE_OBJECT,
        dst_bucket: WRITABLE_BUCKET,
        dst_object: dst,
        src_info: copy_source(&info, WRITABLE_BYTES),
        src_opts: ObjectOptions::default(),
        dst_opts: ObjectOptions::default(),
    };
    let plan = layer.prepare_copy_object(&ctx, spec(COPIED_OBJECT)).await.unwrap();
    assert!((plan.pool_idx as usize) < pools.server_pools.len(), "the plan names one of the pools of the node: {}", plan.pool_idx);

    let copied = layer.copy_object(&ctx, spec(COPIED_OBJECT)).await.unwrap();
    assert_eq!(copied.name, COPIED_OBJECT, "the copy answers the name it made");

    let tagged = layer.put_object_tags(&ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), "env=prod", ObjectOptions::default()).await.unwrap();
    assert_eq!(tagged.user_tags.as_str(), "env=prod", "the tags a caller set are the tags the write answers");
    let tags = layer.get_object_tags(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(tags.map(|tags| tags.string()), Some("env=prod".to_string()), "the surface reads the tags back");

    let metadata = layer
        .put_object_metadata(
            &ctx,
            WRITABLE_BUCKET,
            SURFACE_OBJECT,
            ObjectOptions {
                m_time: s3lite_time::Timestamp::from_secs_nanos(1_700_000_500, 0),
                eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _: Option<Error>| {
                    info.user_defined.insert("owner".to_string(), "team-a".to_string());
                    (ReplicateDecision::default(), None)
                })),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(metadata.user_defined.get("owner").map(String::as_str), Some("team-a"), "the callback of the caller wrote the metadata it was handed");
    let kept = layer.get_object_info(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(kept.user_defined.get("owner").map(String::as_str), Some("team-a"), "the pool that holds the copy kept the new metadata for the next read");

    let untagged = layer.delete_object_tags(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(untagged.user_tags, "", "the tags of the name are gone once the surface deletes them");

    let deleted = ObjectLayer::delete_object(&layer, &ctx, WRITABLE_BUCKET, COPIED_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(deleted.name, COPIED_OBJECT, "the delete answers the name it removed");
    let missing = layer.get_object_info(&ctx, WRITABLE_BUCKET, COPIED_OBJECT, ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&missing), "the copied name is gone from every drive: {missing:#}");

    let (deleted, errs) = layer
        .delete_objects(
            &ctx,
            WRITABLE_BUCKET,
            vec![ObjectToDelete { object_v: ObjectV { object_name: SURFACE_OBJECT.to_string(), version_id: String::new() }, ..Default::default() }],
            ObjectOptions::default(),
        )
        .await;
    assert!(errs.iter().all(Option::is_none), "the bulk delete answered no error: {errs:?}");
    assert_eq!(deleted.iter().map(|object| object.object_name.as_str()).collect::<Vec<_>>(), [SURFACE_OBJECT]);

    let gone = ObjectInfo { version_id: NULL_VERSION_ID.to_string(), ..Default::default() };
    let asked = layer.restore_request(&ctx, ObjectRef::new(WRITABLE_BUCKET, "a-name-nothing-wrote"), post(1, s3lite_time::Timestamp::from_secs_nanos(1_800_000_000, 0)), gone).await;
    match asked {
        Err(refused) => assert!(is_err_version_not_found(&refused), "a POST restore of a name no pool holds answers the absence of the version: {refused:#}"),
        Ok(_) => panic!("a POST restore of a name no pool holds must not answer a status"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_runs_a_multipart_upload_from_its_start_to_its_completion() {
    let (pools, _) = writable_pools(1, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let started = layer.new_multipart_upload(&ctx, WRITABLE_BUCKET, UPLOAD_OBJECT, ObjectOptions::default()).await.unwrap();
    assert!(!started.upload_id.is_empty(), "an initiated upload answers with an id");
    let upload = UploadRef::new(WRITABLE_BUCKET, UPLOAD_OBJECT, &started.upload_id);

    let uploads = layer
        .list_multipart_uploads(&ctx, ListUploadsArgs { bucket: WRITABLE_BUCKET, prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 })
        .await
        .unwrap();
    assert_eq!(uploads.uploads.iter().map(|upload| upload.upload_id.as_str()).collect::<Vec<_>>(), [started.upload_id.as_str()], "the open upload is listed by the bucket it belongs to");

    let first = first_part();
    let part1 = layer.put_object_part(&ctx, PartRef { upload, part_id: 1 }, body_of(&first), ObjectOptions::default()).await.unwrap();
    assert_eq!((part1.part_number, part1.size), (1, first.len() as i64));

    let source = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, COPIED_OBJECT), body_of(SECOND_PART), ObjectOptions::default()).await.unwrap();
    let part2 = layer
        .copy_object_part(
            &ctx,
            CopyPartSpec {
                copy: CopySpec {
                    src_bucket: WRITABLE_BUCKET,
                    src_object: COPIED_OBJECT,
                    dst_bucket: WRITABLE_BUCKET,
                    dst_object: UPLOAD_OBJECT,
                    src_info: copy_source(&source, SECOND_PART),
                    src_opts: ObjectOptions::default(),
                    dst_opts: ObjectOptions::default(),
                },
                upload_id: &started.upload_id,
                part_id: 2,
                start_offset: 0,
                length: SECOND_PART.len() as i64,
            },
        )
        .await
        .unwrap();
    assert_eq!((part2.part_number, part2.size), (2, SECOND_PART.len() as i64), "a part copied out of another name lands with the length of the range");

    let info = layer.get_multipart_info(&ctx, upload, ObjectOptions::default()).await.unwrap();
    assert_eq!((info.bucket.as_str(), info.object.as_str()), (WRITABLE_BUCKET, UPLOAD_OBJECT), "the upload answers the name it was started for");

    let parts = layer.list_object_parts(&ctx, upload, ALL_PARTS, ObjectOptions::default()).await.unwrap();
    assert_eq!(parts.parts.iter().map(|part| part.part_number).collect::<Vec<_>>(), [1, 2], "both parts of the upload are listed");

    let completed = layer
        .complete_multipart_upload(
            &ctx,
            upload,
            vec![
                CompletePart { part_number: 1, e_tag: part1.e_tag, size: part1.size, ..Default::default() },
                CompletePart { part_number: 2, e_tag: part2.e_tag, size: part2.size, ..Default::default() },
            ],
            ObjectOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(completed.size, (first.len() + SECOND_PART.len()) as i64, "the completed object is as large as all its parts");

    let second = layer.new_multipart_upload(&ctx, WRITABLE_BUCKET, UPLOAD_OBJECT, ObjectOptions::default()).await.unwrap();
    let second_upload = UploadRef::new(WRITABLE_BUCKET, UPLOAD_OBJECT, &second.upload_id);
    layer.put_object_part(&ctx, PartRef { upload: second_upload, part_id: 1 }, body_of(FIRST_PART), ObjectOptions::default()).await.unwrap();
    layer.abort_multipart_upload(&ctx, second_upload, ObjectOptions::default()).await.unwrap();
    let uploads = layer
        .list_multipart_uploads(&ctx, ListUploadsArgs { bucket: WRITABLE_BUCKET, prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 })
        .await
        .unwrap();
    assert!(uploads.uploads.iter().all(|upload| upload.upload_id != second.upload_id), "an aborted upload is no longer open");

    let unknown = UploadRef::new(WRITABLE_BUCKET, UPLOAD_OBJECT, UNKNOWN_UPLOAD);
    let refused = layer.get_multipart_info(&ctx, unknown, ObjectOptions::default()).await.unwrap_err();
    assert!(find_err::<_, InvalidUploadID>(&refused).is_some(), "an upload id no pool holds is refused: {refused:#}");
}
