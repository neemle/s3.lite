use crate::internal::rest;
use crate::cmd::storage_rest_client::Values;

/// What a storage REST call sends: the query values and an optional body of `length` bytes (-1 when unknown).
pub struct RestReq {
    pub values: Values,
    pub body: Option<rest::RequestBody>,
    pub length: i64,
}

impl RestReq {
/// A call without a body.
    pub fn query(values: Values) -> RestReq {
        RestReq { values, body: None, length: -1 }
    }

/// A call with a body of `length` bytes (-1 when unknown).
    pub(crate) fn with_body(values: Values, body: rest::RequestBody, length: i64) -> RestReq {
        RestReq { values, body: Some(body), length }
    }
}
