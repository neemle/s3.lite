//! More replies of a native admin handler: plain text (kv config, YAML job definitions) and the error of an S3-style API
//! error mapping.
use super::admin::{AdminCall, AdminErr, AdminResult};
use super::reply::set_header;
use s3lite_services::cmd::to_api_error;
use base64::Engine as _;
use axum::body::Body;
use axum::response::Response;

impl AdminCall {
    /// 200 with a text body.
    pub(crate) fn ok_text(&self, text: impl Into<String>) -> AdminResult {
        let mut resp = Response::new(Body::from(text.into()));
        set_header(&mut resp, "content-type", "text/plain; charset=utf-8");
        Ok(resp)
    }

    /// The error reply of an error as the S3 API maps it (`toAPIError`), for the calls of the object layer.
    pub(crate) fn fail_s3(&self, err: &anyhow::Error) -> AdminErr {
        self.fail_api(to_api_error(&self.ctx, err))
    }
}
