//! Remaining client paths: signature flavours of streaming uploads and the health check probe outcomes.
use s3lite_s3client::{ObjectUpload, PayloadChecksums};
use crate::common::*;
use crate::fake::{Fake, Resp};
use crate::memstore::MemS3;
use s3lite_s3client::{credentials, Options, PutObjectOptions};
use std::time::Duration;

#[tokio::test]
async fn v2_clients_stream_the_body_without_chunk_signatures() {
    let s3 = MemS3::start().await;
    let c = client_with(&s3.fake, |o| o.creds = credentials::new_static_v2(AK, SK, ""));
    c.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"v2 body".to_vec()), 7), PutObjectOptions::default()).await.unwrap();
    let r = s3.fake.last();
    assert_eq!(r.body, b"v2 body");
    assert!(r.header("content-encoding").is_none());
    assert!(r.header("authorization").unwrap().starts_with("AWS AKIAIOSFODNN7EXAMPLE:"));
    assert_eq!(s3.get("bucket/o").unwrap(), b"v2 body");
}

#[tokio::test]
async fn anonymous_clients_send_unsigned_requests() {
    let s3 = MemS3::start().await;
    let c = client_with(&s3.fake, |o| o.creds = credentials::new_static_v4("", "", ""));
    c.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"anon".to_vec()), 4), PutObjectOptions::default()).await.unwrap();
    let r = s3.fake.last();
    assert!(r.header("authorization").is_none());
    assert_eq!(r.body, b"anon");
    assert_eq!(s3.get("bucket/o").unwrap(), b"anon");
}

#[tokio::test]
async fn a_caller_supplied_payload_hash_disables_the_chunk_chain() {
    let s3 = MemS3::start().await;
    let core = core(&s3.fake);
    let data = b"hashed by the caller".to_vec();
    let sha = s3lite_s3client::s3utils::sum_sha256_hex(&data);
    core.put_object(&(), ObjectUpload::new("bucket", "o", rd(data.clone()), data.len() as i64), PayloadChecksums::new("", &sha), PutObjectOptions::default()).await.unwrap();
    // this path buffers the body only when md5 / checksums are asked for; otherwise it streams with the given hash
    let r = s3.fake.last();
    assert_eq!(r.header("x-amz-content-sha256"), Some(sha.as_str()));
    assert!(r.header("content-encoding").is_none());
    assert_eq!(r.body, data);
}

async fn dead_port() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    format!("127.0.0.1:{}", l.local_addr().unwrap().port())
}

async fn offline_client(address: &str) -> s3lite_s3client::Client {
    let c = s3lite_s3client::new(address, Options::<()> { creds: credentials::new_static_v4(AK, SK, ""), max_retries: 1, ..Default::default() }).unwrap();
    // the stop function is dropped on purpose: the background check runs for the life of the test
    let _stop = c.health_check(Duration::from_secs(1)).unwrap();
    assert!(c.bucket_exists(&(), "bucket").await.is_err());
    assert!(c.is_offline());
    c
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_probe_answered_with_a_service_error_brings_the_client_back_online() {
    let address = dead_port().await;
    let c = offline_client(&address).await;
    let _fake = Fake::start_on(&address, |_| Resp::error(404, "NoSuchBucket", "probe bucket does not exist")).await;
    let mut online = false;
    for _ in 0..40 {
        if c.is_online() {
            online = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(online, "an answering endpoint is an online endpoint");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_probe_that_times_out_keeps_the_client_offline() {
    let address = dead_port().await;
    let c = offline_client(&address).await;
    let fake = Fake::start_on(&address, |_| Resp { stall: true, ..Resp::new(200) }).await;
    // two probe rounds: the first one is cut after 3 seconds
    tokio::time::sleep(Duration::from_millis(4500)).await;
    assert!(c.is_offline());
    assert!(fake.count() >= 1, "the probe reached the endpoint");
}
