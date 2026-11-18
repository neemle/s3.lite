//! Panic paths: user supplied callbacks and readers that panic must not poison the client or its credentials.
use s3lite_s3client::{ObjectUpload};
use crate::common::*;
use crate::memstore::MemS3;
use s3lite_s3client::credentials::{self, Provider, Value};
use s3lite_s3client::{PutObjectOptions};
use s3lite_testkit::{catch_panic, panic_message};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

struct Flaky {
    calls: AtomicI32,
}

impl Provider for Flaky {
    fn retrieve(&self) -> anyhow::Result<Value> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("provider exploded");
        }
        Ok(Value { access_key_id: AK.into(), secret_access_key: SK.into(), session_token: String::new(), signer_type: credentials::SIGNATURE_V4 })
    }

    fn is_expired(&self) -> bool {
        false
    }
}

#[test]
fn a_panicking_provider_leaves_the_credentials_usable() {
    let c = credentials::new(Box::new(Flaky { calls: AtomicI32::new(0) }));
    let r = catch_panic(|| c.get_value());
    assert_eq!(r.unwrap_err(), "provider exploded");
    // the cache locks were released by the unwinding: the next call retrieves again and succeeds
    assert_eq!(c.get_value().unwrap().access_key_id, AK);
    assert_eq!(c.get_value().unwrap().access_key_id, AK);
    assert!(!c.is_expired());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panicking_token_callback_surfaces_in_the_caller() {
    let flag = Arc::new(AtomicI32::new(0));
    let f2 = flag;
    let c = credentials::new_sts_web_identity(
        "http://127.0.0.1:1",
        Box::new(move || {
            if f2.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("token callback exploded");
            }
            Err(anyhow::anyhow!("no token"))
        }),
    )
    .unwrap();
    assert_eq!(catch_panic(|| c.get_value()).unwrap_err(), "token callback exploded");
    assert_eq!(c.get_value().unwrap_err().to_string(), "no token", "the provider is still callable");
}

struct Bomb;

impl tokio::io::AsyncRead for Bomb {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, _buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        panic!("reader exploded");
    }
}

#[tokio::test]
async fn a_panicking_reader_stays_inside_the_calling_task() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let c2 = c.clone();
    let join = tokio::spawn(async move { c2.put_object(&(), ObjectUpload::new("bucket", "o", boxed(Bomb), 10), PutObjectOptions::default()).await });
    let error = join.await.unwrap_err();
    assert!(error.is_panic());
    assert_eq!(panic_message(error.into_panic().as_ref()), "reader exploded");
    // the client is shared state: it keeps working after the panic
    c.put_object(&(), ObjectUpload::new("bucket", "ok", rd(b"fine".to_vec()), 4), PutObjectOptions::default()).await.unwrap();
    assert_eq!(s3.get("bucket/ok").unwrap(), b"fine");
    assert!(c.bucket_exists(&(), "bucket").await.unwrap());
}

#[tokio::test]
async fn a_panic_during_an_unknown_size_upload_leaves_the_upload_for_the_server_to_expire() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let c2 = c.clone();
    let join = tokio::spawn(async move { c2.put_object(&(), ObjectUpload::new("bucket", "o", boxed(Bomb), -1), PutObjectOptions::default()).await });
    assert!(join.await.unwrap_err().is_panic());
    // there is no cleanup on unwinding: the multipart upload that was initiated stays open
    assert_eq!(s3.state.lock().unwrap().uploads.len(), 1);
    assert!(s3.state.lock().unwrap().aborted.is_empty());
    assert!(c.bucket_exists(&(), "bucket").await.unwrap());
}

