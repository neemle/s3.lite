//! Listing and multi-object delete.
use s3lite_s3client::{ListV2Args};
use crate::common::*;
use crate::fake::{Fake, Resp};
use crate::memstore::MemS3;
use s3lite_s3client::{ListArgs};
use s3lite_s3client::{ListObjectsOptions, ObjectInfo, RemoveObjectsOptions, to_error_response};
use tokio::sync::mpsc;

async fn collect(mut receiver: mpsc::Receiver<ObjectInfo>) -> Vec<ObjectInfo> {
    let mut out = Vec::new();
    while let Some(o) = receiver.recv().await {
        out.push(o);
    }
    out
}

fn keys(v: &[ObjectInfo]) -> Vec<String> {
    v.iter().map(|o| o.key.clone()).collect()
}

async fn populated() -> MemS3 {
    let s3 = MemS3::start().await;
    for k in ["a.txt", "dir/b.txt", "dir/c.txt", "dir/sub/d.txt", "e.txt", "space key.txt", "z/"] {
        s3.put(&format!("bucket/{k}"), k.as_bytes());
    }
    s3
}

#[tokio::test]
async fn recursive_listing_pages_through_all_keys() {
    let s3 = populated().await;
    s3.state.lock().unwrap().page_size = 2;
    let c = client(&s3.fake);
    let got = collect(c.list_objects(&(), "bucket", ListObjectsOptions { recursive: true, ..Default::default() })).await;
    assert_eq!(keys(&got), ["a.txt", "dir/b.txt", "dir/c.txt", "dir/sub/d.txt", "e.txt", "space key.txt", "z/"]);
    assert!(got.iter().all(|o| o.err.is_none()));
    assert_eq!(got[0].size, 5);
    assert_eq!(got[0].storage_class, "STANDARD");
    assert_eq!(got[0].e_tag.len(), 32);
    let requests = s3.fake.requests();
    assert_eq!(requests.len(), 4, "7 keys in pages of 2");
    assert_eq!(requests[0].q("list-type"), Some("2"));
    assert_eq!(requests[0].q("fetch-owner"), Some("true"));
    assert_eq!(requests[0].q("encoding-type"), Some("url"));
    assert!(requests[1].q("continuation-token").is_some());
    assert_eq!(requests[0].q("delimiter"), Some(""));
}

#[tokio::test]
async fn non_recursive_listing_returns_common_prefixes() {
    let s3 = populated().await;
    let c = client(&s3.fake);
    let got = collect(c.list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert_eq!(keys(&got), ["a.txt", "e.txt", "space key.txt", "dir/", "z/"], "objects first, then the common prefixes");
    assert_eq!(s3.fake.last().q("delimiter"), Some("/"));
    let sub = collect(c.list_objects(&(), "bucket", ListObjectsOptions { prefix: "dir/".into(), max_keys: 10, ..Default::default() })).await;
    assert_eq!(keys(&sub), ["dir/b.txt", "dir/c.txt", "dir/sub/"]);
    let r = s3.fake.last();
    assert_eq!((r.q("prefix"), r.q("max-keys"), r.q("metadata")), (Some("dir/"), Some("10"), None), "no extension flag is sent");
    // start-after only on the first request
    let after = collect(c.list_objects(&(), "bucket", ListObjectsOptions { recursive: true, start_after: "dir/c.txt".into(), ..Default::default() })).await;
    assert_eq!(keys(&after), ["dir/sub/d.txt", "e.txt", "space key.txt", "z/"]);
    assert_eq!(s3.fake.last().q("start-after"), Some("dir/c.txt"));
}

#[tokio::test]
async fn v1_listing_follows_markers() {
    let s3 = populated().await;
    s3.state.lock().unwrap().page_size = 3;
    let c = client(&s3.fake);
    let got = collect(c.list_objects(&(), "bucket", ListObjectsOptions { use_v1: true, recursive: true, max_keys: 3, start_after: String::new(), ..Default::default() })).await;
    assert_eq!(got.len(), 7);
    let reqs = s3.fake.requests();
    assert!(reqs[0].q("list-type").is_none());
    assert_eq!(reqs[1].q("marker"), Some("dir/c.txt"));
}

#[tokio::test]
async fn versioned_listing_marks_delete_markers_and_prefixes() {
    let body = "<ListVersionsResult><EncodingType>url</EncodingType><IsTruncated>true</IsTruncated><NextKeyMarker>k2</NextKeyMarker><NextVersionIdMarker>vm</NextVersionIdMarker>\
        <Version><Key>k1</Key><VersionId>v1</VersionId><IsLatest>true</IsLatest><ETag>&quot;e&quot;</ETag><Size>3</Size><UserMetadata><X-Amz-Meta-A>b</X-Amz-Meta-A></UserMetadata><UserTags>t=1</UserTags><ChecksumCRC32>c</ChecksumCRC32><ChecksumCRC32C>c</ChecksumCRC32C><ChecksumSHA1>c</ChecksumSHA1><ChecksumSHA256>c</ChecksumSHA256></Version>\
        <DeleteMarker><Key>k1</Key><VersionId>v0</VersionId><IsLatest>false</IsLatest></DeleteMarker><CommonPrefixes><Prefix>p%2F</Prefix></CommonPrefixes><Unknown/></ListVersionsResult>";
    let last = "<ListVersionsResult><IsTruncated>false</IsTruncated><Version><Key>k3</Key><VersionId>v3</VersionId></Version></ListVersionsResult>";
    let fake = Fake::start(move |r| if r.q("key-marker").is_some() { Resp::xml(200, last) } else { Resp::xml(200, body) }).await;
    let c = client(&fake);
    let got = collect(c.list_objects(&(), "bucket", ListObjectsOptions { with_versions: true, max_keys: 5, recursive: true, ..Default::default() })).await;
    assert_eq!(keys(&got), ["k1", "k1", "p/", "k3"]);
    assert_eq!((got[0].version_id.as_str(), got[0].is_latest, got[0].is_delete_marker), ("v1", true, false));
    assert_eq!(got[0].user_metadata.get("X-Amz-Meta-A").map(String::as_str), Some("b"));
    assert_eq!(got[0].user_tags.get("t").map(String::as_str), Some("1"));
    assert_eq!(got[0].checksum_sha256, "c");
    assert!(got[1].is_delete_marker);
    let reqs = fake.requests();
    assert!(reqs[0].has_query("versions") && reqs[0].q("max-keys") == Some("5") && reqs[0].q("metadata").is_none());
    assert_eq!((reqs[1].q("key-marker"), reqs[1].q("version-id-marker")), (Some("k2"), Some("vm")));
    // truncated without markers stops instead of looping
    let stuck = constant(Resp::xml(200, "<ListVersionsResult><IsTruncated>true</IsTruncated><Version><Key>a</Key></Version></ListVersionsResult>")).await;
    assert_eq!(collect(client(&stuck).list_objects(&(), "bucket", ListObjectsOptions { with_versions: true, ..Default::default() })).await.len(), 1);
    assert_eq!(stuck.count(), 1);
}

#[tokio::test]
async fn listing_errors_arrive_as_a_final_item() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let c = client(&fake);
    let got = collect(c.list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert_eq!(got.len(), 1);
    assert_eq!(to_error_response(got[0].err.as_ref().unwrap()).code, "AccessDenied");
    let bad = collect(c.list_objects(&(), "x", ListObjectsOptions::default())).await;
    assert_eq!(to_error_response(bad[0].err.as_ref().unwrap()).code, "InvalidBucketName");
    let long = collect(c.list_objects(&(), "bucket", ListObjectsOptions { prefix: "p".repeat(1025), ..Default::default() })).await;
    assert!(long[0].err.is_some());
    // malformed bodies
    let junk = constant(Resp::ok().body(b"<<")).await;
    let got = collect(client(&junk).list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert!(got[0].err.is_some());
    let got = collect(client(&junk).list_objects(&(), "bucket", ListObjectsOptions { with_versions: true, ..Default::default() })).await;
    assert!(got[0].err.is_some());
    // an error document with status 200
    let inline = constant(Resp::xml(200, "<Error><Code>SlowDown</Code><Message>later</Message></Error>")).await;
    let got = collect(client(&inline).list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    let e = to_error_response(got[0].err.as_ref().unwrap());
    assert_eq!((e.code.as_str(), e.status_code), ("SlowDown", 200));
    // a truncated response body
    let cut = constant(Resp { truncate: true, ..Resp::xml(200, "<ListBucketResult>") }).await;
    let got = collect(client(&cut).list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert!(got[0].err.is_some());
}

#[tokio::test]
async fn dropping_the_receiver_stops_the_listing_task() {
    let s3 = populated().await;
    s3.state.lock().unwrap().page_size = 1;
    let c = client(&s3.fake);
    let mut receiver = c.list_objects(&(), "bucket", ListObjectsOptions { recursive: true, ..Default::default() });
    assert!(receiver.recv().await.is_some());
    drop(receiver);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(s3.fake.count() < 7, "listing stops early, saw {} requests", s3.fake.count());
}

#[tokio::test]
async fn core_listing_returns_raw_pages() {
    let s3 = populated().await;
    let core = s3lite_s3client::new_core(&s3.fake.host(), s3lite_s3client::Options::<()> { creds: s3lite_s3client::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), ..Default::default() }).unwrap();
    let v1 = core.list_objects("bucket", ListArgs { prefix: "dir/", marker: "", delimiter: "/", max_keys: 2 }).await.unwrap();
    assert_eq!(v1.contents.len(), 2);
    assert!(v1.is_truncated);
    assert_eq!(v1.next_continuation_token, "dir/c.txt", "NextMarker of v1");
    assert_eq!(v1.common_prefixes.len(), 0);
    let r = s3.fake.last();
    assert_eq!((r.q("prefix"), r.q("delimiter"), r.q("max-keys"), r.q("marker")), (Some("dir/"), Some("/"), Some("2"), Some("")));
    let v2 = core.list_objects_v2("bucket", ListV2Args { prefix: "", start_after: "", continuation_token: "", delimiter: "/", max_keys: 0 }).await.unwrap();
    assert_eq!(v2.name, "b");
    assert_eq!(v2.encoding_type, "url");
    assert_eq!(v2.common_prefixes.iter().map(|p| p.prefix.as_str()).collect::<Vec<_>>(), ["dir/", "z/"]);
    let page = core.list_objects_v2("bucket", ListV2Args { prefix: "", start_after: "a.txt", continuation_token: "a.txt", delimiter: "", max_keys: 1 }).await.unwrap();
    let r = s3.fake.last();
    assert_eq!((r.q("continuation-token"), r.q("start-after"), r.q("max-keys")), (Some("a.txt"), Some("a.txt"), Some("1")));
    assert!(page.is_truncated);
    assert!(core.list_objects("x", ListArgs { prefix: "", marker: "", delimiter: "", max_keys: 0 }).await.is_err());
    assert!(core.list_objects_v2("x", ListV2Args { prefix: "", start_after: "", continuation_token: "", delimiter: "", max_keys: 0 }).await.is_err());
    // decoding of url encoded keys, v1 NextMarker fallback to the last key or prefix
    let enc = constant(Resp::xml(200, "<ListBucketResult><EncodingType>url</EncodingType><Prefix>a%2B+b</Prefix><Delimiter>%2F</Delimiter><StartAfter>s%20t</StartAfter><IsTruncated>true</IsTruncated><Contents><Key>a%20b%2Bc</Key></Contents><CommonPrefixes><Prefix>zz%2F</Prefix></CommonPrefixes></ListBucketResult>")).await;
    let core = s3lite_s3client::new_core(&enc.host(), s3lite_s3client::Options::<()> { creds: s3lite_s3client::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), ..Default::default() }).unwrap();
    let r = core.list_objects("bucket", ListArgs { prefix: "", marker: "", delimiter: "", max_keys: 0 }).await.unwrap();
    assert_eq!((r.prefix.as_str(), r.delimiter.as_str(), r.start_after.as_str(), r.contents[0].key.as_str()), ("a+ b", "/", "s t", "a b+c"));
    assert_eq!(r.next_continuation_token, "zz/", "the greater of last key and last prefix");
}

#[tokio::test]
async fn multi_delete_batches_keys_and_reports_per_key_errors() {
    let s3 = populated().await;
    let c = client(&s3.fake);
    let (sender, receiver) = mpsc::channel(10);
    for k in ["a.txt", "fail-1", "e.txt"] {
        sender.send(ObjectInfo { key: k.into(), version_id: if k == "e.txt" { "v9".into() } else { String::new() }, ..Default::default() }).await.unwrap();
    }
    drop(sender);
    let mut errs = c.remove_objects(&(), "bucket", receiver, RemoveObjectsOptions { governance_bypass: true });
    let first = errs.recv().await.unwrap();
    assert_eq!(first.object_name, "fail-1");
    assert_eq!(to_error_response(first.err.as_ref().unwrap()).code, "AccessDenied");
    assert!(errs.recv().await.is_none());
    let r = s3.fake.last();
    assert_eq!((r.method.as_str(), r.has_query("delete"), r.header("x-amz-bypass-governance-retention")), ("POST", true, Some("true")));
    assert!(r.body_str().contains("<Key>e.txt</Key><VersionId>v9</VersionId>"));
    assert!(r.header("content-md5").is_some());
    assert!(s3.get("bucket/a.txt").is_none() && s3.get("bucket/e.txt").is_none());
    // invalid bucket
    let (sender, receiver) = mpsc::channel(1);
    drop(sender);
    let mut errs = c.remove_objects(&(), "x", receiver, RemoveObjectsOptions::default());
    assert_eq!(to_error_response(errs.recv().await.unwrap().err.as_ref().unwrap()).code, "InvalidBucketName");
    // an empty channel sends nothing
    let (sender, receiver) = mpsc::channel(1);
    drop(sender);
    let before = s3.fake.count();
    let mut errs = c.remove_objects(&(), "bucket", receiver, RemoveObjectsOptions::default());
    assert!(errs.recv().await.is_none());
    assert_eq!(s3.fake.count(), before);
}

#[tokio::test]
async fn multi_delete_failures_are_reported_for_every_key_of_the_batch() {
    let down = constant(Resp::error(500, "InternalError", "boom")).await;
    let c = client(&down);
    let (sender, receiver) = mpsc::channel(4);
    for k in ["a", "b"] {
        sender.send(ObjectInfo { key: k.into(), ..Default::default() }).await.unwrap();
    }
    drop(sender);
    let mut errs = c.remove_objects(&(), "bucket", receiver, RemoveObjectsOptions::default());
    let mut names = Vec::new();
    while let Some(e) = errs.recv().await {
        assert!(e.err.unwrap().to_string().contains("boom"));
        names.push(e.object_name);
    }
    assert_eq!(names, ["a", "b"]);
    for (response, what) in [(Resp::ok().body(b"<<"), "xml"), (Resp::ok().body(b""), "empty")] {
        let fake = constant(response).await;
        let (sender, receiver) = mpsc::channel(1);
        sender.send(ObjectInfo { key: "k".into(), ..Default::default() }).await.unwrap();
        drop(sender);
        let mut errs = client(&fake).remove_objects(&(), "bucket", receiver, RemoveObjectsOptions::default());
        let got = errs.recv().await;
        assert!(got.is_some_and(|g| g.object_name == "k"), "{}", what);
    }
    let cut = constant(Resp { truncate: true, ..Resp::xml(200, "<DeleteResult>") }).await;
    let (sender, receiver) = mpsc::channel(1);
    sender.send(ObjectInfo { key: "k".into(), ..Default::default() }).await.unwrap();
    drop(sender);
    let mut errs = client(&cut).remove_objects(&(), "bucket", receiver, RemoveObjectsOptions::default());
    assert_eq!(errs.recv().await.unwrap().object_name, "k");
}

#[tokio::test]
async fn large_delete_batches_are_split_at_one_thousand_keys() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let (sender, receiver) = mpsc::channel(64);
    let feeder = tokio::spawn(async move {
        for i in 0..1500 {
            sender.send(ObjectInfo { key: format!("k{i}"), ..Default::default() }).await.unwrap();
        }
    });
    let mut errs = c.remove_objects(&(), "bucket", receiver, RemoveObjectsOptions::default());
    assert!(errs.recv().await.is_none());
    feeder.await.unwrap();
    let posts: Vec<_> = s3.fake.requests().into_iter().filter(|r| r.has_query("delete")).collect();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].body_str().matches("<Object>").count(), 1000);
    assert_eq!(posts[1].body_str().matches("<Object>").count(), 500);
}
