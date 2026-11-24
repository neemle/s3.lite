//! The JSON replies of the admin calls: a value that cannot be encoded is an internal error, not a broken reply.
use super::admin_support::admin_call;
use super::server::TestServer;
use crate::cmd::rest_kit::ok_json_line;

struct Unserializable;

impl serde::Serialize for Unserializable {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("no value"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_value_that_cannot_be_encoded_is_an_internal_error_and_a_value_that_can_is_a_reply() {
    let server = TestServer::start("json-replies").await;
    let (call, _ctx) = admin_call(&server, "GET", "/api/v1/x", &[]);

    assert!(call.ok_json(&Unserializable).is_err());
    assert!(call.ok_json(&1).is_ok());
    assert!(ok_json_line(&call, &Unserializable).is_err());
    assert!(ok_json_line(&call, &1).is_ok());
}
