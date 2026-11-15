//! Rust-only: `rest::RoundTripper` over a `reqwest::Client` (the internode transport). The impl sits next to the trait
//! because of the orphan rule; the response body is buffered.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

#[async_trait::async_trait]
impl RoundTripper for reqwest::Client {
    async fn RoundTrip(&self, req: HttpRequest) -> Result<HttpResponse> {
        let method = reqwest::Method::from_bytes(req.Method.as_bytes())?;
        let mut b = self.request(method, req.URL.clone()).headers(req.Header.clone());
        if let Some(mut body) = req.Body {
            b = b.body(readAll(&mut body)?);
        }
        let resp = b.send().await?;
        let status = resp.status();
        let header = resp.headers().clone();
        let data = resp.bytes().await?;
        Ok(HttpResponse {
            Status: status.to_string(),
            StatusCode: status.as_u16(),
            Header: header,
            Body: Box::new(NopCloser(std::io::Cursor::new(data))),
        })
    }
}

// readAll drains a request body into memory (reqwest needs the whole body to retry/redirect).
fn readAll(body: &mut dyn std::io::Read) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    body.read_to_end(&mut buf)?;
    Ok(buf)
}
