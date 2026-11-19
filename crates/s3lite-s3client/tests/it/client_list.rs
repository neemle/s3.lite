//! Listing and multi-object delete.
use crate::common::*;
use crate::fake::{Resp};
use crate::memstore::MemS3;
use s3lite_s3client::{ListObjectsOptions, ObjectInfo, to_error_response};
use tokio::sync::mpsc;

async fn collect(mut receiver: mpsc::Receiver<ObjectInfo>) -> Vec<ObjectInfo> {
    let mut out = Vec::new();
    while let Some(recv) = receiver.recv().await {
        out.push(recv);
    }
    out
}

fn keys(object_infos: &[ObjectInfo]) -> Vec<String> {
    object_infos.iter().map(|item| item.key.clone()).collect()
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
    let test_client = client(&s3.fake);
    let got = collect(test_client.list_objects(&(), "bucket", ListObjectsOptions { recursive: true, ..Default::default() })).await;
    assert_eq!(keys(&got), ["a.txt", "dir/b.txt", "dir/c.txt", "dir/sub/d.txt", "e.txt", "space key.txt", "z/"]);
    assert!(got.iter().all(|item| item.err.is_none()));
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
async fn listing_errors_arrive_as_a_final_item() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let test_client = client(&fake);
    let got = collect(test_client.list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert_eq!(got.len(), 1);
    assert_eq!(to_error_response(got[0].err.as_ref().unwrap()).code, "AccessDenied");
    let bad = collect(test_client.list_objects(&(), "x", ListObjectsOptions::default())).await;
    assert_eq!(to_error_response(bad[0].err.as_ref().unwrap()).code, "InvalidBucketName");
    let long = collect(test_client.list_objects(&(), "bucket", ListObjectsOptions { prefix: "p".repeat(1025), ..Default::default() })).await;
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
    let error_response = to_error_response(got[0].err.as_ref().unwrap());
    assert_eq!((error_response.code.as_str(), error_response.status_code), ("SlowDown", 200));
    // a truncated response body
    let cut = constant(Resp { truncate: true, ..Resp::xml(200, "<ListBucketResult>") }).await;
    let got = collect(client(&cut).list_objects(&(), "bucket", ListObjectsOptions::default())).await;
    assert!(got[0].err.is_some());
}

#[tokio::test]
async fn dropping_the_receiver_stops_the_listing_task() {
    let s3 = populated().await;
    s3.state.lock().unwrap().page_size = 1;
    let test_client = client(&s3.fake);
    let mut receiver = test_client.list_objects(&(), "bucket", ListObjectsOptions { recursive: true, ..Default::default() });
    assert!(receiver.recv().await.is_some());
    drop(receiver);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(s3.fake.count() < 7, "listing stops early, saw {} requests", s3.fake.count());
}

