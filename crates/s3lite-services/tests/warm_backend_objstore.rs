//! The cloud tier adapter (`CloudTier`, shared by the Azure and GCS backends) against the in-memory object store:
//! single request and multipart uploads, ranged reads, delete, the "in use" probe and the error translation.
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::ObjectStoreExt;
use s3lite_services::cmd::*;
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

fn tier(prefix: &str) -> (CloudTier, Arc<InMemory>) {
    let mem = Arc::new(InMemory::new());
    let cloud_tier = CloudTier { store: mem.clone(), bucket: "bkt".into(), prefix: prefix.into(), storage_class: String::new() };
    (cloud_tier, mem)
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

async fn read_all(mut reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>) -> Vec<u8> {
    let mut buffer = Vec::new();
    reader.read_to_end(&mut buffer).await.unwrap();
    buffer
}

#[tokio::test]
async fn small_object_round_trip_below_the_prefix() {
    let (cloud_tier, mem) = tier("tier1");
    let body = data(1000);
    cloud_tier.put("a/b", Box::new(std::io::Cursor::new(body.clone())), body.len() as i64, HashMap::new()).await.unwrap();
    assert_eq!(mem.get(&Path::from("tier1/a/b")).await.unwrap().bytes().await.unwrap().to_vec(), body);
    assert_eq!(read_all(cloud_tier.get("a/b", 0, 0).await.unwrap()).await, body);
}

#[tokio::test]
async fn the_length_limits_what_is_uploaded() {
    let (cloud_tier, _) = tier("");
    let body = data(100);
    cloud_tier.put("o", Box::new(std::io::Cursor::new(body.clone())), 40, HashMap::new()).await.unwrap();
    assert_eq!(read_all(cloud_tier.get("o", 0, 0).await.unwrap()).await, body[..40].to_vec());
}

#[tokio::test]
async fn large_object_goes_up_in_parts() {
    let (cloud_tier, _) = tier("");
    let body = data((17 << 20) + 5);
    cloud_tier.put("big", Box::new(std::io::Cursor::new(body.clone())), body.len() as i64, HashMap::new()).await.unwrap();
    assert_eq!(read_all(cloud_tier.get("big", 0, 0).await.unwrap()).await, body);
}

#[tokio::test]
async fn ranges_are_bounded_or_open_ended() {
    let (cloud_tier, _) = tier("");
    let body = data(500);
    cloud_tier.put("r", Box::new(std::io::Cursor::new(body.clone())), 500, HashMap::new()).await.unwrap();
    assert_eq!(read_all(cloud_tier.get("r", 10, 20).await.unwrap()).await, body[10..30].to_vec());
    assert_eq!(read_all(cloud_tier.get("r", 450, 0).await.unwrap()).await, body[450..].to_vec());
}

#[tokio::test]
async fn remove_and_in_use() {
    let (cloud_tier, _) = tier("p");
    assert!(!cloud_tier.in_use().await.unwrap());
    cloud_tier.put("x", Box::new(std::io::Cursor::new(vec![1u8; 3])), 3, HashMap::new()).await.unwrap();
    assert!(cloud_tier.in_use().await.unwrap());
    cloud_tier.remove("x").await.unwrap();
    assert!(!cloud_tier.in_use().await.unwrap());
}

#[tokio::test]
async fn a_missing_object_is_object_not_found() {
    let (cloud_tier, _) = tier("");
    let error = match cloud_tier.get("nope", 0, 0).await {
        Ok(_) => panic!("expected an error"),
        Err(test_error) => test_error,
    };
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some(), "{error:#}");
}

#[test]
fn a_missing_container_is_bucket_not_found() {
    let (cloud_tier, _) = tier("");
    let generic = object_store::Error::Generic { store: "MicrosoftAzure", source: "status 404: ContainerNotFound".into() };
    let err = cloud_tier.to_object_error(generic, "obj");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&err).is_some(), "{err:#}");
}
