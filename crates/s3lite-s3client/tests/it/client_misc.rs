//! Remaining client paths: signature flavours of streaming uploads and the health check probe outcomes.
use s3lite_s3client::{ObjectUpload};
use crate::common::*;
use crate::memstore::MemS3;
use s3lite_s3client::{credentials, PutObjectOptions};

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

