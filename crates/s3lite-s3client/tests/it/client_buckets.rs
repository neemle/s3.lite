//! Bucket level calls against the scripted endpoint.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{to_error_response};

#[tokio::test]
async fn bucket_exists_maps_not_found_to_false() {
    let fake = Fake::start(|item| match item.path.as_str() {
        "/found/" => Resp::ok(),
        "/gone/" => Resp::new(404),
        _ => Resp::error(403, "AccessDenied", "denied"),
    })
    .await;
    let test_client = client(&fake);
    assert!(test_client.bucket_exists(&(), "found").await.unwrap());
    assert!(!test_client.bucket_exists(&(), "gone").await.unwrap());
    assert_eq!(to_error_response(&test_client.bucket_exists(&(), "other").await.unwrap_err()).code, "AccessDenied");
    assert!(test_client.bucket_exists(&(), "x").await.is_err());
    assert_eq!(fake.requests()[0].method, "HEAD");
}

