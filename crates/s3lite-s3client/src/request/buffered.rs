use bytes::Bytes;
use crate::base::Result;
use crate::xml;
use crate::request::constants::DEFAULT_REGION;
use crate::request::http_err::resp_to_error;

/// An answer whose body has been read to its end.
pub(in super::super) struct Buffered {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub body: Bytes,
}

impl Buffered {
/// Reads the body of the response; a body that breaks off is the error.
    pub(super) async fn of(response: reqwest::Response) -> Result<Buffered> {
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        response.bytes().await.map(|body| Buffered { status, headers, body }).map_err(anyhow::Error::new)
    }

/// The region a bucket location answer names (an empty answer is the default region, `EU` is the old name of eu-west-1).
    pub(super) fn into_location(self, bucket: &str) -> Result<String> {
        if self.status != 200 {
            return Err(anyhow::Error::new(resp_to_error(self.status, &self.headers, &self.body, bucket, "")));
        }
        let location = match xml::parse(&self.body) {
            Ok(n) => n.text.trim().to_string(),
            Err(_) => String::new(),
        };
        Ok(match location.as_str() {
            "" => DEFAULT_REGION.to_string(),
            "EU" => "eu-west-1".to_string(),
            other => other.to_string(),
        })
    }
}
