use super::RoundTripper;
use crate::internal::rest::{self, RequestBody};
use bytes::Bytes;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn reqwest_rejects_a_non_http_target_before_attempting_a_network_connection() {
    let reqwest = reqwest::Client::new();
    let url = url::Url::parse("file:///tmp/storage").unwrap();
    let client = rest::new_client(&url, Arc::new(reqwest.clone()), None);
    let body = RequestBody::Buffer(Bytes::from_static(b"object"));
    let request = client.new_request(&CancellationToken::new(), "PUT", url, Some(body)).unwrap();
    let error = reqwest.round_trip(request).await.err().unwrap();
    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
}

#[test]
fn an_unreadable_upload_body_preserves_the_io_error() {
    let mut directory = std::fs::File::open(env!("CARGO_MANIFEST_DIR")).unwrap();
    let error = super::read_all(&mut directory).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::IsADirectory);
}
