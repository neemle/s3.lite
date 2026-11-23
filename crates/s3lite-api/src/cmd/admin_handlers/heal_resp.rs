use crate::cmd::*;
use s3lite_ctx::Ctx;
use bytes::Bytes;

#[derive(Debug, Clone, Default)]
pub struct HealResp {
    pub resp_bytes: Vec<u8>,
    pub api_err: APIError,
    pub err_body: String,
}

impl HealResp {
/// The error of the reply: the API error, with the message of the heal when it has one.
    pub fn error(&self) -> APIError {
        let mut err = self.api_err.clone();
        if !self.err_body.is_empty() {
            err.description = self.err_body.clone();
        }
        err
    }

/// The body of the reply once the answer is on its way: the heal status, or the JSON of the error.
    pub fn body(&self, ctx: &Ctx, path: &str, deployment_id: &str) -> Bytes {
        if self.api_err == *NO_ERROR {
            return Bytes::from(self.resp_bytes.clone());
        }
        Bytes::from(encode_response_json(&get_api_error_response(ctx, self.error(), path, "", deployment_id)))
    }
}
