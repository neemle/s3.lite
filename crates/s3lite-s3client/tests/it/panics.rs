//! Panic paths: user supplied callbacks and readers that panic must not poison the client or its credentials.
use s3lite_s3client::{ObjectUpload};
use crate::common::*;
use crate::memstore::MemS3;
use s3lite_s3client::{PutObjectOptions};
use s3lite_testkit::panic_message;

struct Bomb;

impl tokio::io::AsyncRead for Bomb {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, _buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        panic!("reader exploded");
    }
}

#[tokio::test]
async fn a_panicking_reader_stays_inside_the_calling_task() {
    let s3 = MemS3::start().await;
    let test_client = client(&s3.fake);
    let c2 = test_client.clone();
    let join = tokio::spawn(async move { c2.put_object(&(), ObjectUpload::new("bucket", "o", boxed(Bomb), 10), PutObjectOptions::default()).await });
    let error = join.await.unwrap_err();
    assert!(error.is_panic());
    assert_eq!(panic_message(error.into_panic().as_ref()), "reader exploded");
    // the client is shared state: it keeps working after the panic
    test_client.put_object(&(), ObjectUpload::new("bucket", "ok", rd(b"fine".to_vec()), 4), PutObjectOptions::default()).await.unwrap();
    assert_eq!(s3.get("bucket/ok").unwrap(), b"fine");
    assert!(test_client.bucket_exists(&(), "bucket").await.unwrap());
}

#[tokio::test]
async fn a_panic_during_an_unknown_size_upload_leaves_the_upload_for_the_server_to_expire() {
    let s3 = MemS3::start().await;
    let test_client = client(&s3.fake);
    let c2 = test_client.clone();
    let join = tokio::spawn(async move { c2.put_object(&(), ObjectUpload::new("bucket", "o", boxed(Bomb), -1), PutObjectOptions::default()).await });
    assert!(join.await.unwrap_err().is_panic());
    // there is no cleanup on unwinding: the multipart upload that was initiated stays open
    assert_eq!(s3.state.lock().unwrap().uploads.len(), 1);
    assert!(s3.state.lock().unwrap().aborted.is_empty());
    assert!(test_client.bucket_exists(&(), "bucket").await.unwrap());
}

