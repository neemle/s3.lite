//! Rust-only: `rest::RoundTripper` over a `reqwest::Client` (the internode transport). The impl sits next to the trait
//! because of the orphan rule; the response body is buffered.
#![warn(unused_must_use)]
#![warn(unused_must_use)]
use crate::internal::rest::client::{HttpRequest, HttpResponse, NopCloser, RoundTripper};
use crate::prelude::Result;

#[async_trait::async_trait]
impl RoundTripper for reqwest::Client {
    async fn round_trip(&self, req: HttpRequest) -> Result<HttpResponse> {
        let method = reqwest::Method::from_bytes(req.method.as_bytes())?;
        let mut builder = self.request(method, req.url.clone()).headers(req.header.clone());
        if let Some(mut body) = req.body {
            builder = builder.body(read_all(&mut body)?);
        }
        let response = builder.send().await?;
        let status = response.status();
        let header = response.headers().clone();
        let data = response.bytes().await?;
        Ok(HttpResponse {
            status: status.to_string(),
            status_code: status.as_u16(),
            header: header,
            body: Box::new(NopCloser(std::io::Cursor::new(data))),
        })
    }
}

// readAll drains a request body into memory (reqwest needs the whole body to retry/redirect).
fn read_all(body: &mut dyn std::io::Read) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    body.read_to_end(&mut buffer)?;
    Ok(buffer)
}

#[cfg(test)]
mod tests;
