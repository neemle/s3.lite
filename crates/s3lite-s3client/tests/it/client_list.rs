//! Listing and multi-object delete.
use crate::common::*;
use crate::fake::{Fake, Resp};
use crate::memstore::MemS3;
use s3lite_s3client::{ListArgs};
use s3lite_s3client::{ListObjectsOptions, ObjectInfo, RemoveObjectsOptions, ToErrorResponse};
use tokio::sync::mpsc;

async fn collect(mut rx: mpsc::Receiver<ObjectInfo>) -> Vec<ObjectInfo> {
    let mut out = Vec::new();
    while let Some(o) = rx.recv().await {
        out.push(o);
    }
    out
}

fn keys(v: &[ObjectInfo]) -> Vec<String> {
    v.iter().map(|o| o.Key.clone()).collect()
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
    let got = collect(c.ListObjects(&(), "bucket", ListObjectsOptions { Recursive: true, ..Default::default() })).await;
    assert_eq!(keys(&got), ["a.txt", "dir/b.txt", "dir/c.txt", "dir/sub/d.txt", "e.txt", "space key.txt", "z/"]);
    assert!(got.iter().all(|o| o.Err.is_none()));
    assert_eq!(got[0].Size, 5);
    assert_eq!(got[0].StorageClass, "STANDARD");
    assert_eq!(got[0].ETag.len(), 32);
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
    let got = collect(c.ListObjects(&(), "bucket", ListObjectsOptions::default())).await;
    assert_eq!(keys(&got), ["a.txt", "e.txt", "space key.txt", "dir/", "z/"], "objects first, then the common prefixes");
    assert_eq!(s3.fake.last().q("delimiter"), Some("/"));
    let sub = collect(c.ListObjects(&(), "bucket", ListObjectsOptions { Prefix: "dir/".into(), MaxKeys: 10, ..Default::default() })).await;
    assert_eq!(keys(&sub), ["dir/b.txt", "dir/c.txt", "dir/sub/"]);
    let r = s3.fake.last();
    assert_eq!((r.q("prefix"), r.q("max-keys"), r.q("metadata")), (Some("dir/"), Some("10"), None), "no extension flag is sent");
    // start-after only on the first request
    let after = collect(c.ListObjects(&(), "bucket", ListObjectsOptions { Recursive: true, StartAfter: "dir/c.txt".into(), ..Default::default() })).await;
    assert_eq!(keys(&after), ["dir/sub/d.txt", "e.txt", "space key.txt", "z/"]);
    assert_eq!(s3.fake.last().q("start-after"), Some("dir/c.txt"));
}

#[tokio::test]
async fn v1_listing_follows_markers() {
    let s3 = populated().await;
    s3.state.lock().unwrap().page_size = 3;
    let c = client(&s3.fake);
    let got = collect(c.ListObjects(&(), "bucket", ListObjectsOptions { UseV1: true, Recursive: true, MaxKeys: 3, StartAfter: String::new(), ..Default::default() })).await;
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
    let got = collect(c.ListObjects(&(), "bucket", ListObjectsOptions { WithVersions: true, MaxKeys: 5, Recursive: true, ..Default::default() })).await;
    assert_eq!(keys(&got), ["k1", "k1", "p/", "k3"]);
    assert_eq!((got[0].VersionID.as_str(), got[0].IsLatest, got[0].IsDeleteMarker), ("v1", true, false));
    assert_eq!(got[0].UserMetadata.get("X-Amz-Meta-A").map(String::as_str), Some("b"));
    assert_eq!(got[0].UserTags.get("t").map(String::as_str), Some("1"));
    assert_eq!(got[0].ChecksumSHA256, "c");
    assert!(got[1].IsDeleteMarker);
    let reqs = fake.requests();
    assert!(reqs[0].has_query("versions") && reqs[0].q("max-keys") == Some("5") && reqs[0].q("metadata").is_none());
    assert_eq!((reqs[1].q("key-marker"), reqs[1].q("version-id-marker")), (Some("k2"), Some("vm")));
    // truncated without markers stops instead of looping
    let stuck = constant(Resp::xml(200, "<ListVersionsResult><IsTruncated>true</IsTruncated><Version><Key>a</Key></Version></ListVersionsResult>")).await;
    assert_eq!(collect(client(&stuck).ListObjects(&(), "bucket", ListObjectsOptions { WithVersions: true, ..Default::default() })).await.len(), 1);
    assert_eq!(stuck.count(), 1);
}

#[tokio::test]
async fn listing_errors_arrive_as_a_final_item() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let c = client(&fake);
    let got = collect(c.ListObjects(&(), "bucket", ListObjectsOptions::default())).await;
    assert_eq!(got.len(), 1);
    assert_eq!(ToErrorResponse(got[0].Err.as_ref().unwrap()).Code, "AccessDenied");
    let bad = collect(c.ListObjects(&(), "x", ListObjectsOptions::default())).await;
    assert_eq!(ToErrorResponse(bad[0].Err.as_ref().unwrap()).Code, "InvalidBucketName");
    let long = collect(c.ListObjects(&(), "bucket", ListObjectsOptions { Prefix: "p".repeat(1025), ..Default::default() })).await;
    assert!(long[0].Err.is_some());
    // malformed bodies
    let junk = constant(Resp::ok().body(b"<<")).await;
    let got = collect(client(&junk).ListObjects(&(), "bucket", ListObjectsOptions::default())).await;
    assert!(got[0].Err.is_some());
    let got = collect(client(&junk).ListObjects(&(), "bucket", ListObjectsOptions { WithVersions: true, ..Default::default() })).await;
    assert!(got[0].Err.is_some());
    // an error document with status 200
    let inline = constant(Resp::xml(200, "<Error><Code>SlowDown</Code><Message>later</Message></Error>")).await;
    let got = collect(client(&inline).ListObjects(&(), "bucket", ListObjectsOptions::default())).await;
    let e = ToErrorResponse(got[0].Err.as_ref().unwrap());
    assert_eq!((e.Code.as_str(), e.StatusCode), ("SlowDown", 200));
    // a truncated response body
    let cut = constant(Resp { truncate: true, ..Resp::xml(200, "<ListBucketResult>") }).await;
    let got = collect(client(&cut).ListObjects(&(), "bucket", ListObjectsOptions::default())).await;
    assert!(got[0].Err.is_some());
}

#[tokio::test]
async fn dropping_the_receiver_stops_the_listing_task() {
    let s3 = populated().await;
    s3.state.lock().unwrap().page_size = 1;
    let c = client(&s3.fake);
    let mut rx = c.ListObjects(&(), "bucket", ListObjectsOptions { Recursive: true, ..Default::default() });
    assert!(rx.recv().await.is_some());
    drop(rx);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(s3.fake.count() < 7, "listing stops early, saw {} requests", s3.fake.count());
}

#[tokio::test]
async fn core_listing_returns_raw_pages() {
    let s3 = populated().await;
    let core = s3lite_s3client::NewCore(&s3.fake.host(), s3lite_s3client::Options::<()> { Creds: s3lite_s3client::credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), ..Default::default() }).unwrap();
    let v1 = core.ListObjects("bucket", ListArgs { prefix: "dir/", marker: "", delimiter: "/", maxKeys: 2 }).await.unwrap();
    assert_eq!(v1.Contents.len(), 2);
    assert!(v1.IsTruncated);
    assert_eq!(v1.NextContinuationToken, "dir/c.txt", "NextMarker of v1");
    assert_eq!(v1.CommonPrefixes.len(), 0);
    let r = s3.fake.last();
    assert_eq!((r.q("prefix"), r.q("delimiter"), r.q("max-keys"), r.q("marker")), (Some("dir/"), Some("/"), Some("2"), Some("")));
    let v2 = core.ListObjectsV2("bucket", "", "", "", "/", 0).await.unwrap();
    assert_eq!(v2.Name, "b");
    assert_eq!(v2.EncodingType, "url");
    assert_eq!(v2.CommonPrefixes.iter().map(|p| p.Prefix.as_str()).collect::<Vec<_>>(), ["dir/", "z/"]);
    let page = core.ListObjectsV2("bucket", "", "a.txt", "a.txt", "", 1).await.unwrap();
    let r = s3.fake.last();
    assert_eq!((r.q("continuation-token"), r.q("start-after"), r.q("max-keys")), (Some("a.txt"), Some("a.txt"), Some("1")));
    assert!(page.IsTruncated);
    assert!(core.ListObjects("x", ListArgs { prefix: "", marker: "", delimiter: "", maxKeys: 0 }).await.is_err());
    assert!(core.ListObjectsV2("x", "", "", "", "", 0).await.is_err());
    // decoding of url encoded keys, v1 NextMarker fallback to the last key or prefix
    let enc = constant(Resp::xml(200, "<ListBucketResult><EncodingType>url</EncodingType><Prefix>a%2B+b</Prefix><Delimiter>%2F</Delimiter><StartAfter>s%20t</StartAfter><IsTruncated>true</IsTruncated><Contents><Key>a%20b%2Bc</Key></Contents><CommonPrefixes><Prefix>zz%2F</Prefix></CommonPrefixes></ListBucketResult>")).await;
    let core = s3lite_s3client::NewCore(&enc.host(), s3lite_s3client::Options::<()> { Creds: s3lite_s3client::credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), ..Default::default() }).unwrap();
    let r = core.ListObjects("bucket", ListArgs { prefix: "", marker: "", delimiter: "", maxKeys: 0 }).await.unwrap();
    assert_eq!((r.Prefix.as_str(), r.Delimiter.as_str(), r.StartAfter.as_str(), r.Contents[0].Key.as_str()), ("a+ b", "/", "s t", "a b+c"));
    assert_eq!(r.NextContinuationToken, "zz/", "the greater of last key and last prefix");
}

#[tokio::test]
async fn multi_delete_batches_keys_and_reports_per_key_errors() {
    let s3 = populated().await;
    let c = client(&s3.fake);
    let (tx, rx) = mpsc::channel(10);
    for k in ["a.txt", "fail-1", "e.txt"] {
        tx.send(ObjectInfo { Key: k.into(), VersionID: if k == "e.txt" { "v9".into() } else { String::new() }, ..Default::default() }).await.unwrap();
    }
    drop(tx);
    let mut errs = c.RemoveObjects(&(), "bucket", rx, RemoveObjectsOptions { GovernanceBypass: true });
    let first = errs.recv().await.unwrap();
    assert_eq!(first.ObjectName, "fail-1");
    assert_eq!(ToErrorResponse(first.Err.as_ref().unwrap()).Code, "AccessDenied");
    assert!(errs.recv().await.is_none());
    let r = s3.fake.last();
    assert_eq!((r.method.as_str(), r.has_query("delete"), r.header("x-amz-bypass-governance-retention")), ("POST", true, Some("true")));
    assert!(r.body_str().contains("<Key>e.txt</Key><VersionId>v9</VersionId>"));
    assert!(r.header("content-md5").is_some());
    assert!(s3.get("bucket/a.txt").is_none() && s3.get("bucket/e.txt").is_none());
    // invalid bucket
    let (tx, rx) = mpsc::channel(1);
    drop(tx);
    let mut errs = c.RemoveObjects(&(), "x", rx, RemoveObjectsOptions::default());
    assert_eq!(ToErrorResponse(errs.recv().await.unwrap().Err.as_ref().unwrap()).Code, "InvalidBucketName");
    // an empty channel sends nothing
    let (tx, rx) = mpsc::channel(1);
    drop(tx);
    let before = s3.fake.count();
    let mut errs = c.RemoveObjects(&(), "bucket", rx, RemoveObjectsOptions::default());
    assert!(errs.recv().await.is_none());
    assert_eq!(s3.fake.count(), before);
}

#[tokio::test]
async fn multi_delete_failures_are_reported_for_every_key_of_the_batch() {
    let down = constant(Resp::error(500, "InternalError", "boom")).await;
    let c = client(&down);
    let (tx, rx) = mpsc::channel(4);
    for k in ["a", "b"] {
        tx.send(ObjectInfo { Key: k.into(), ..Default::default() }).await.unwrap();
    }
    drop(tx);
    let mut errs = c.RemoveObjects(&(), "bucket", rx, RemoveObjectsOptions::default());
    let mut names = Vec::new();
    while let Some(e) = errs.recv().await {
        assert!(e.Err.unwrap().to_string().contains("boom"));
        names.push(e.ObjectName);
    }
    assert_eq!(names, ["a", "b"]);
    for (resp, what) in [(Resp::ok().body(b"<<"), "xml"), (Resp::ok().body(b""), "empty")] {
        let fake = constant(resp).await;
        let (tx, rx) = mpsc::channel(1);
        tx.send(ObjectInfo { Key: "k".into(), ..Default::default() }).await.unwrap();
        drop(tx);
        let mut errs = client(&fake).RemoveObjects(&(), "bucket", rx, RemoveObjectsOptions::default());
        let got = errs.recv().await;
        assert!(got.is_some_and(|g| g.ObjectName == "k"), "{}", what);
    }
    let cut = constant(Resp { truncate: true, ..Resp::xml(200, "<DeleteResult>") }).await;
    let (tx, rx) = mpsc::channel(1);
    tx.send(ObjectInfo { Key: "k".into(), ..Default::default() }).await.unwrap();
    drop(tx);
    let mut errs = client(&cut).RemoveObjects(&(), "bucket", rx, RemoveObjectsOptions::default());
    assert_eq!(errs.recv().await.unwrap().ObjectName, "k");
}

#[tokio::test]
async fn large_delete_batches_are_split_at_one_thousand_keys() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let (tx, rx) = mpsc::channel(64);
    let feeder = tokio::spawn(async move {
        for i in 0..1500 {
            tx.send(ObjectInfo { Key: format!("k{i}"), ..Default::default() }).await.unwrap();
        }
    });
    let mut errs = c.RemoveObjects(&(), "bucket", rx, RemoveObjectsOptions::default());
    assert!(errs.recv().await.is_none());
    feeder.await.unwrap();
    let posts: Vec<_> = s3.fake.requests().into_iter().filter(|r| r.has_query("delete")).collect();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].body_str().matches("<Object>").count(), 1000);
    assert_eq!(posts[1].body_str().matches("<Object>").count(), 500);
}
