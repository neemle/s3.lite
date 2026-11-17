//! Response headers of the legacy helpers: `setObjectHeaders`, `setPutObjHeaders` and the like write into a
//! `ResponseWriter`; an operation lets them write into a `Sink` and hands the collected headers to s3s with `Sink::apply`.
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_services::vendor::net_http::{BufferedResponseWriter, ResponseWriter};
use s3s::S3Response;

/// Runs a helper that sets headers on an `http::HeaderMap` (the hash helpers) and copies what it set into the writer: a
/// name the helper set replaces the writer's entry.
pub(crate) fn set_headers(w: &mut dyn ResponseWriter, f: impl FnOnce(&mut HeaderMap)) {
    let mut map = HeaderMap::new();
    f(&mut map);
    w.Header().set_from_header_map(&map);
}

/// A status the response must carry although the typed output of s3s cannot express it (HEAD answers 200 whatever the
/// output holds, and s3s ignores `S3Response::status` of the typed operations): the front applies it to the reply.
#[derive(Clone, Copy)]
pub(crate) struct StatusOverride(pub http::StatusCode);

/// An in-memory response writer: the headers (and the status) the helpers set, nothing is sent from here.
#[derive(Default)]
pub(crate) struct Sink(pub BufferedResponseWriter);

impl Sink {
    pub(crate) fn writer(&mut self) -> &mut dyn ResponseWriter {
        &mut self.0
    }

    /// The first value of a header written so far (empty when the helpers did not set it).
    pub(crate) fn get(&self, name: &str) -> String {
        self.0.HeaderMap.Get(name)
    }

    /// The headers set so far as an http header map (names in lower case, values as the wire carries them).
    pub(crate) fn header_map(&self) -> HeaderMap {
        let mut out = HeaderMap::new();
        let named = self
            .0
            .HeaderMap
            .iter()
            .filter_map(|(n, values)| HeaderName::from_bytes(n.to_ascii_lowercase().as_bytes()).ok().map(|n| (n, values)));
        for (name, values) in named {
            let wires = values.iter().filter_map(|v| HeaderValue::from_bytes(&self.0.HeaderMap.WireBytes(v)).ok());
            for value in wires {
                out.append(name.clone(), value);
            }
        }
        out
    }

    /// The headers set so far are added to the s3s response (a header of the same name replaces the one s3s derived from
    /// the output fields); a status the helpers wrote (`WriteHeader`) becomes the status of the response.
    pub(crate) fn apply<T>(self, resp: &mut S3Response<T>) {
        let status = u16::try_from(self.0.Code).ok().and_then(|c| http::StatusCode::from_u16(c).ok());
        // HeaderMap::extend replaces the values of a name once and appends the following ones, as the helpers wrote them.
        resp.headers.extend(self.header_map());
        if let Some(status) = status {
            resp.status = Some(status);
            resp.extensions.insert(StatusOverride(status));
        }
    }
}
