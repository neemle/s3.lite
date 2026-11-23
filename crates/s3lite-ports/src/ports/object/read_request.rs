use s3lite_types::cmd::HTTPRangeSpec;

// ReadRequest carries the range and the request headers of an object read.
pub struct ReadRequest {
    pub rs: Option<HTTPRangeSpec>,
    pub headers: ::http::HeaderMap,
}
