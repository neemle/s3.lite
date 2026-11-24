use super::*;
use crate::internal::ioutil::IoCloser;

// The request body of a call is read to its end by the transport; closing the adapter has nothing left to release.
#[tokio::test]
async fn closing_the_adapter_of_a_request_body_succeeds() {
    let mut body = SyncReqBody(Box::new(tokio::io::empty()));
    assert!(body.close().is_ok());
}
