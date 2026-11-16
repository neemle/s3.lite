//! The cloud tier adapter (`CloudTier`, shared by the Azure and GCS backends) against the in-memory object store:
//! single request and multipart uploads, ranged reads, delete, the "in use" probe and the error translation.
#![allow(non_snake_case)]
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};
use s3lite_services::cmd::*;
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

fn tier(prefix: &str) -> (CloudTier, Arc<InMemory>) {
    let mem = Arc::new(InMemory::new());
    let t = CloudTier { store: mem.clone(), Bucket: "bkt".into(), Prefix: prefix.into(), StorageClass: String::new() };
    (t, mem)
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

async fn read_all(mut r: Box<dyn tokio::io::AsyncRead + Unpin + Send>) -> Vec<u8> {
    let mut v = Vec::new();
    r.read_to_end(&mut v).await.unwrap();
    v
}

#[tokio::test]
async fn small_object_round_trip_below_the_prefix() {
    let (t, mem) = tier("tier1");
    let body = data(1000);
    t.put("a/b", Box::new(std::io::Cursor::new(body.clone())), body.len() as i64, HashMap::new(), None).await.unwrap();
    assert_eq!(mem.get(&Path::from("tier1/a/b")).await.unwrap().bytes().await.unwrap().to_vec(), body);
    assert_eq!(read_all(t.get("a/b", 0, 0).await.unwrap()).await, body);
}

#[tokio::test]
async fn the_length_limits_what_is_uploaded() {
    let (t, _) = tier("");
    let body = data(100);
    t.put("o", Box::new(std::io::Cursor::new(body.clone())), 40, HashMap::new(), None).await.unwrap();
    assert_eq!(read_all(t.get("o", 0, 0).await.unwrap()).await, body[..40].to_vec());
}

#[tokio::test]
async fn large_object_goes_up_in_parts() {
    let (t, _) = tier("");
    let body = data((17 << 20) + 5);
    t.put("big", Box::new(std::io::Cursor::new(body.clone())), body.len() as i64, HashMap::new(), None).await.unwrap();
    assert_eq!(read_all(t.get("big", 0, 0).await.unwrap()).await, body);
}

#[tokio::test]
async fn ranges_are_bounded_or_open_ended() {
    let (t, _) = tier("");
    let body = data(500);
    t.put("r", Box::new(std::io::Cursor::new(body.clone())), 500, HashMap::new(), None).await.unwrap();
    assert_eq!(read_all(t.get("r", 10, 20).await.unwrap()).await, body[10..30].to_vec());
    assert_eq!(read_all(t.get("r", 450, 0).await.unwrap()).await, body[450..].to_vec());
}

#[tokio::test]
async fn remove_and_in_use() {
    let (t, _) = tier("p");
    assert!(!t.inUse().await.unwrap());
    t.put("x", Box::new(std::io::Cursor::new(vec![1u8; 3])), 3, HashMap::new(), None).await.unwrap();
    assert!(t.inUse().await.unwrap());
    t.remove("x").await.unwrap();
    assert!(!t.inUse().await.unwrap());
}

#[tokio::test]
async fn a_missing_object_is_object_not_found() {
    let (t, _) = tier("");
    let err = match t.get("nope", 0, 0).await {
        Ok(_) => panic!("expected an error"),
        Err(e) => e,
    };
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&err).is_some(), "{err:#}");
}

#[test]
fn a_missing_container_is_bucket_not_found() {
    let (t, _) = tier("");
    let e = object_store::Error::Generic { store: "MicrosoftAzure", source: "status 404: ContainerNotFound".into() };
    let err = t.toObjectError(e, "obj");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&err).is_some(), "{err:#}");
}
