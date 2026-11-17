//! Response headers of the legacy helpers: `setObjectHeaders`, `setPutObjHeaders` and the like write into a
//! `ResponseWriter`; an operation lets them write into a `Sink` and hands the collected headers to s3s with `Sink::apply`.
use http::{HeaderName, HeaderValue};
use s3lite_services::vendor::net_http::{BufferedResponseWriter, ResponseWriter};
use s3s::S3Response;

/// An in-memory response writer: the headers (and the status) the helpers set, nothing is sent from here.
#[derive(Default)]
pub(crate) struct Sink(pub BufferedResponseWriter);

impl Sink {
    pub(crate) fn writer(&mut self) -> &mut dyn ResponseWriter {
        &mut self.0
    }

    /// The headers set so far are added to the s3s response (a header of the same name replaces the one s3s derived from
    /// the output fields); a status the helpers wrote (`WriteHeader`) becomes the status of the response.
    pub(crate) fn apply<T>(self, resp: &mut S3Response<T>) {
        for (name, values) in self.0.HeaderMap.iter() {
            let Ok(name) = HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()) else { continue };
            for (i, v) in values.iter().enumerate() {
                let wire = self.0.HeaderMap.WireBytes(v);
                let Ok(value) = HeaderValue::from_bytes(&wire) else { continue };
                if i == 0 {
                    resp.headers.insert(name.clone(), value);
                } else {
                    resp.headers.append(name.clone(), value);
                }
            }
        }
        if self.0.Code > 0 && let Ok(status) = http::StatusCode::from_u16(self.0.Code as u16) {
            resp.status = Some(status);
        }
    }
}
