//! Response headers of the helpers: `setObjectHeaders`, `setPutObjHeaders` and the like write into an `http::HeaderMap`; an
//! operation lets them write into a `Sink` and hands the collected headers to s3s with `Sink::apply`.
use http::{Extensions, HeaderMap, StatusCode};
use s3lite_http::internal::http::hdr;
use s3s::S3Response;

/// A status the response must carry although the typed output of s3s cannot express it (HEAD answers 200 whatever the
/// output holds, and s3s ignores `S3Response::status` of the typed operations): the front applies it to the reply.
#[derive(Clone, Copy)]
pub(crate) struct StatusOverride(pub StatusCode);

impl StatusOverride {
    fn apply(status: Option<StatusCode>, response_status: &mut Option<StatusCode>, extensions: &mut Extensions) {
        if let Some(status) = status {
            *response_status = Some(status);
            extensions.insert(Self(status));
        }
    }
}

/// The XML document a response carries instead of the one s3s wrote from its typed output (for a field of the S3 surface of
/// this server that the output type has not): the front puts it in the body of the reply.
#[derive(Clone)]
pub(crate) struct XmlDocument(pub Vec<u8>);

/// The headers (and the status) the helpers set; nothing is sent from here.
#[derive(Default)]
pub(crate) struct Sink {
    pub headers: HeaderMap,
    pub status: Option<StatusCode>,
}

impl Sink {
    /// The first value of a header written so far (empty when the helpers did not set it).
    pub(crate) fn get(&self, name: &str) -> String {
        hdr::get(&self.headers, name)
    }

    /// The headers set so far are added to the s3s response (a header of the same name replaces the one s3s derived from
    /// the output fields); a status the helpers wrote becomes the status of the response.
    pub(crate) fn apply<T>(self, response: &mut S3Response<T>) {
        // HeaderMap::extend replaces the values of a name once and appends the following ones, as the helpers wrote them.
        response.headers.extend(self.headers);
        StatusOverride::apply(self.status, &mut response.status, &mut response.extensions);
    }
}

#[cfg(test)]
mod tests;
