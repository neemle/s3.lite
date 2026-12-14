//! The calls about one object: its information, body, removal, tags, retention, listing and copy.
use crate::endpoint::{client, constant, core, document};
use s3lite_s3client::{
    CopyObjectOptions, GetObjectOptions, GetObjectTaggingOptions, ListObjectsOptions, ListV2Args, ObjectRef,
};
use s3lite_s3client::{PutObjectTaggingOptions, RemoveObjectOptions, RemoveObjectTaggingOptions, StatObjectOptions};
use s3lite_testkit::scripted_http::{Fake, Resp};
use tokio::io::AsyncReadExt;

fn head() -> Resp {
    Resp::ok()
        .header("ETag", "\"abc\"")
        .header("Content-Type", "text/plain")
        .header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT")
        .header("x-amz-meta-owner", "carol")
        .header("x-amz-version-id", "v1")
        .header("x-amz-storage-class", "STANDARD")
        .header("x-amz-tagging-count", "2")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_information_of_an_object_comes_from_its_headers() {
    let fake = constant(head().body(b"hello")).await;
    let options = StatObjectOptions {
        version_id: "v1".into(),
        ..Default::default()
    };
    let info = client(&fake)
        .stat_object(&(), "photos", "a/b c", options)
        .await
        .unwrap();
    assert_eq!((info.e_tag.as_str(), info.content_type.as_str()), ("abc", "text/plain"));
    assert_eq!(fake.last().query_value("versionId"), Some("v1"));
    let (partial, error) = client(&fake)
        .stat_object_partial(&(), "photos", "note", StatObjectOptions::default())
        .await;
    assert!(error.is_none() && !partial.e_tag.is_empty());
    let missing = constant(Resp::new(404).header("x-amz-delete-marker", "true")).await;
    let (_, error) = client(&missing)
        .stat_object_partial(&(), "photos", "note", StatObjectOptions::default())
        .await;
    assert!(error.is_some());
    let (_, error) = client(&missing)
        .stat_object_partial(&(), "photos", "", StatObjectOptions::default())
        .await;
    assert!(error.is_some());
    assert!(
        client(&missing)
            .stat_object(&(), "photos", "note", StatObjectOptions::default())
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_body_of_an_object_is_read_by_both_readers() {
    let fake = constant(head().body(b"hello")).await;
    let mut options = GetObjectOptions::default();
    options.set_match_e_tag("abc").unwrap();
    options.set("x-amz-extra", "1");
    let (mut object, info, _) = core(&fake).get_object(&(), "photos", "note", options).await.unwrap();
    let mut text = String::new();
    AsyncReadExt::read_to_string(&mut object, &mut text).await.unwrap();
    assert_eq!((text.as_str(), info.size), ("hello", 5));
    assert!(fake.last().header("if-match").is_some());
    assert!(format!("{object:?}").contains("Object"));
    object.close().unwrap();
    let (mut blocking, _, _) = core(&fake)
        .get_object(&(), "photos", "note", GetObjectOptions::default())
        .await
        .unwrap();
    let read = tokio::task::spawn_blocking(move || {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut blocking, &mut bytes).map(|_| bytes)
    });
    assert_eq!(read.await.unwrap().unwrap(), b"hello");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_is_removed_by_version() {
    let fake = constant(Resp::new(204)).await;
    let mut options = RemoveObjectOptions {
        version_id: "v1".into(),
        force_delete: true,
        ..Default::default()
    };
    options.internal.replication_request = true;
    client(&fake)
        .remove_object(&(), "photos", "note", options)
        .await
        .unwrap();
    assert_eq!(
        (fake.last().method.as_str(), fake.last().query_value("versionId")),
        ("DELETE", Some("v1"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tags_of_an_object_are_read_written_and_removed() {
    let tags = "<TagSet><Tag><Key>colour</Key><Value>red</Value></Tag></TagSet>";
    let fake = constant(document("Tagging", tags)).await;
    let client = client(&fake);
    let options = GetObjectTaggingOptions {
        version_id: "v1".into(),
        ..Default::default()
    };
    let found = client.get_object_tagging(&(), "photos", "note", options).await.unwrap();
    assert_eq!(found.to_map().get("colour").map(String::as_str), Some("red"));
    let target = ObjectRef::new("photos", "note");
    client
        .put_object_tagging(&(), target, &found, PutObjectTaggingOptions::default())
        .await
        .unwrap();
    assert!(fake.last().body_str().contains("colour"));
    client
        .remove_object_tagging(&(), "photos", "note", RemoveObjectTaggingOptions::default())
        .await
        .unwrap();
    assert_eq!(fake.last().method, "DELETE");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_retention_of_an_object_may_be_unset() {
    let content = "<Mode>COMPLIANCE</Mode><RetainUntilDate>2030-01-01T00:00:00Z</RetainUntilDate>";
    let fake = constant(document("Retention", content)).await;
    let (mode, until) = client(&fake)
        .get_object_retention(&(), "photos", "note", "v1")
        .await
        .unwrap();
    assert!(mode.is_some() && until.is_some());
    let unset = constant(document("Retention", "")).await;
    let (mode, until) = client(&unset)
        .get_object_retention(&(), "photos", "note", "")
        .await
        .unwrap();
    assert!(mode.is_none() && until.is_none());
}

fn page(entries: &str, more: &str) -> Resp {
    let truncated = !more.is_empty();
    let next = format!("<NextContinuationToken>{more}</NextContinuationToken>");
    let content = format!(
        "<IsTruncated>{truncated}</IsTruncated>{}{entries}",
        if truncated { &next } else { "" }
    );
    document("ListBucketResult", &content)
}

fn entry(key: &str) -> String {
    let date = "<LastModified>2024-01-02T03:04:05.000Z</LastModified>";
    format!("<Contents><Key>{key}</Key>{date}<ETag>\"e\"</ETag><Size>1</Size></Contents>")
}

async fn two_pages() -> Fake {
    Fake::start(|request| match request.query_value("continuation-token") {
        None => page(
            &format!("{}<CommonPrefixes><Prefix>dir/</Prefix></CommonPrefixes>", entry("a")),
            "next",
        ),
        Some(_) => page(&entry("b"), ""),
    })
    .await
}

async fn listed(fake: &Fake, options: ListObjectsOptions) -> Vec<String> {
    let mut receiver = client(fake).list_objects(&(), "photos", options);
    let mut keys = Vec::new();
    while let Some(info) = receiver.recv().await {
        keys.push(info.key);
    }
    keys
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_follows_its_pages() {
    let fake = two_pages().await;
    let keys = listed(
        &fake,
        ListObjectsOptions {
            with_metadata: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(keys, ["a", "dir/", "b"]);
    let flat = ListObjectsOptions {
        recursive: true,
        prefix: "a".into(),
        ..Default::default()
    };
    assert!(!listed(&fake, flat).await.is_empty());
    let refused = constant(Resp::error(403, "AccessDenied", "no")).await;
    assert_eq!(
        listed(&refused, ListObjectsOptions::default()).await.len(),
        1,
        "the error is the only entry"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_versions_of_a_listing_follow_their_markers() {
    let fake = Fake::start(|request| {
        let version = "<Version><Key>a</Key><VersionId>1</VersionId><IsLatest>true</IsLatest><Size>1</Size></Version>";
        let marker = "<DeleteMarker><Key>b</Key><VersionId>2</VersionId></DeleteMarker>";
        let more = "<IsTruncated>true</IsTruncated><NextKeyMarker>a</NextKeyMarker><NextVersionIdMarker>1</NextVersionIdMarker>";
        match request.query_value("key-marker") {
            None | Some("") => document("ListVersionsResult", &format!("{more}{version}")),
            Some(_) => document("ListVersionsResult", &format!("<IsTruncated>false</IsTruncated>{marker}")),
        }
    })
    .await;
    let options = ListObjectsOptions {
        with_versions: true,
        recursive: true,
        ..Default::default()
    };
    assert_eq!(listed(&fake, options).await, ["a", "b"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_page_of_a_listing_sends_its_arguments() {
    let fake = constant(page(&entry("a"), "next")).await;
    let args = ListV2Args {
        prefix: "a",
        start_after: "0",
        continuation_token: "t",
        delimiter: "/",
        max_keys: 5,
    };
    let result = core(&fake).list_objects_v2("photos", args).await.unwrap();
    assert!(result.is_truncated && result.next_continuation_token == "next" && result.contents.len() == 1);
    let request = fake.last();
    assert_eq!(request.query_value("max-keys"), Some("5"));
    assert_eq!(request.query_value("start-after"), Some("0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_is_copied_from_a_version() {
    let content = "<ETag>\"copied\"</ETag><LastModified>2024-01-02T03:04:05.000Z</LastModified>";
    let fake = constant(document("CopyObjectResult", content)).await;
    let mut options = CopyObjectOptions::default();
    options.source.version_id = "v1".into();
    options.metadata.insert("x-amz-meta-owner".into(), "carol".into());
    let (source, dest) = (ObjectRef::new("photos", "a"), ObjectRef::new("photos", "b"));
    let info = core(&fake).copy_object(&(), source, dest, options).await.unwrap();
    assert_eq!(info.e_tag, "copied");
    assert!(
        fake.last()
            .header("x-amz-copy-source")
            .is_some_and(|value| value.contains("v1"))
    );
    let failed = constant(Resp::error(200, "InternalError", "late failure")).await;
    let failing = core(&failed);
    let copy = failing.copy_object(
        &(),
        ObjectRef::new("photos", "a"),
        ObjectRef::new("photos", "b"),
        Default::default(),
    );
    assert!(copy.await.is_err());
}
