use s3lite_urlkit as url;
use crate::internal::rest;

/// What a peer REST call sends besides its method: the query values and an optional body of `length` bytes (-1 when
/// unknown).
pub struct PeerRequest {
    pub values: Option<url::Values>,
    pub body: Option<rest::RequestBody>,
    pub length: i64,
}

impl PeerRequest {
/// A request without query values and without a body.
    pub fn empty() -> Self {
        Self { values: None, body: None, length: -1 }
    }

/// A request that carries query values only.
    pub fn query(values: url::Values) -> Self {
        Self { values: Some(values), ..Self::empty() }
    }

/// The same request with a body of unknown length.
    pub fn with_body(self, body: rest::RequestBody) -> Self {
        Self { body: Some(body), ..self }
    }
}
