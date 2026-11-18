//! The head of a request as plain data: method, target, headers, host, peer address, TLS flag. It is what the policy
//! condition values and the signature checks of the admin, KMS and STS surfaces read of a request, so they need no
//! net/http-style request: the S3 front and the REST kit build it from the `http` types of their own request. The signature
//! of a request is verified by `sigv4_verify` (admin, STS) and by s3s (S3).
use super::super::*;
use crate::internal::handlers::{self, SourceTrust};
use crate::internal::http as xhttp;
use ::http::{HeaderMap, Method, Uri};
use s3lite_urlkit as url;

/// A request without its body.
#[derive(Clone, Debug)]
pub struct ReqHead {
    pub method: Method,
    /// Path and query as the request line carries them (`/bucket/key?versionId=1`).
    pub target: String,
    pub headers: HeaderMap,
    /// The host the request names (the `Host` header, or the authority of the URI of an HTTP/2 request).
    pub host: String,
    /// The peer address `ip:port` (empty when the request did not come through the server loop).
    pub remote_addr: String,
    /// Whether the connection is TLS.
    pub secure: bool,
    /// The declared body length: 0 for a request without body, -1 when it is not known.
    pub content_length: i64,
    /// The target parsed: the decoded path (`url.Path`), the raw path when it differs, the raw query.
    pub url: url::URL,
    form: url::Values,
    query_ok: bool,
    /// Which peers may tell the server where the request came from; the default trusts any peer.
    source_trust: Option<std::sync::Arc<SourceTrust>>,
}

impl ReqHead {
    /// The head of a request with the parts of its HTTP message.
    pub fn new(method: &Method, uri: &Uri, headers: &HeaderMap, remote_addr: &str, secure: bool) -> ReqHead {
        let target = uri.path_and_query().map_or("/", |path| path.as_str()).to_string();
        let host = match headers.get(::http::header::HOST).and_then(|value| value.to_str().ok()) {
            Some(host) if !host.is_empty() => host.to_string(),
            _ => uri.authority().map(|host_authority| host_authority.as_str().to_string()).unwrap_or_default(),
        };
        let declared = headers.get(::http::header::CONTENT_LENGTH).and_then(|value| value.to_str().ok());
        let content_length = declared.and_then(|value| value.trim().parse::<i64>().ok()).unwrap_or(0);
        let (form, error) = url::parse_query_partial(uri.query().unwrap_or_default());
        let url = url::parse_request_uri(&target).unwrap_or_default();
        ReqHead { method: method.clone(), target, headers: headers.clone(), host, remote_addr: remote_addr.to_string(), secure, content_length, url, form, query_ok: error.is_none(), source_trust: None }
    }

    /// The declared body length of the request (the REST kit knows it better than the header says).
    pub fn with_content_length(mut self, content_length: i64) -> ReqHead {
        self.content_length = content_length;
        self
    }

    /// The trust policy for the source address of the request (the one of the server the request came through).
    pub fn with_source_trust(mut self, trust: std::sync::Arc<SourceTrust>) -> ReqHead {
        self.source_trust = Some(trust);
        self
    }

    /// The first value of a header as text ("" when it is absent or not text).
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or("")
    }

    /// The first value of a header as a Go string ("" when it is absent): any byte of a value is kept.
    pub fn value(&self, name: &str) -> String {
        xhttp::hdr::get(&self.headers, name)
    }

    /// What the source-address helpers (`handlers::GetSourceIP` and the like) read of the request.
    pub fn source(&self) -> s3lite_http::internal::handlers::SourceReq<'_> {
        s3lite_http::internal::handlers::SourceReq {
            headers: &self.headers,
            remote: &self.remote_addr,
            tls: self.secure,
            host: &self.host,
            trust: self.source_trust.as_deref().unwrap_or_else(|| SourceTrust::any_peer()),
        }
    }

    /// The path of the request (the target without its query).
    pub fn path(&self) -> &str {
        self.target.split_once('?').map_or(self.target.as_str(), |(path, _)| path)
    }

    /// The raw query of the request.
    pub fn raw_query(&self) -> &str {
        self.target.split_once('?').map_or("", |(_, query)| query)
    }

    /// The form values of the request (its query).
    pub fn form(&self) -> &url::Values {
        &self.form
    }

    /// The type of the authorization the request carries.
    pub(crate) fn auth_type(&self) -> AuthType {
        classify_auth_type(self.method.as_str(), &self.headers, self.query_ok.then_some(&self.form))
    }

    /// The session token of the request: the header, else the query parameter.
    pub fn session_token(&self) -> String {
        match self.header(xhttp::AMZ_SECURITY_TOKEN) {
            "" => self.form.get_value(xhttp::AMZ_SECURITY_TOKEN),
            token => token.to_string(),
        }
    }

    /// The address of the client as the logs name it: the one the forwarding headers claim when they are trusted, else the
    /// peer (an IPv6 address in brackets).
    pub fn source_ip(&self) -> String {
        handlers::get_source_ip(&self.source())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::http::{HeaderName, HeaderValue};

    fn head(method: &str, target: &str, headers: &[(&str, &str)]) -> ReqHead {
        let mut map = HeaderMap::new();
        for (k, value) in headers {
            map.append(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
        }
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        ReqHead::new(&method, &target.parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", false)
    }

    #[test]
    fn head_reads_target_host_and_query() {
        let request_head = head("GET", "/b/k?versionId=7&prefix=a%2Fb", &[("host", "s3.example:9000")]);
        assert_eq!((request_head.path(), request_head.raw_query(), request_head.host.as_str()), ("/b/k", "versionId=7&prefix=a%2Fb", "s3.example:9000"));
        assert_eq!((request_head.form().get_value("versionId"), request_head.form().get_value("prefix")), ("7".to_string(), "a/b".to_string()));
    }

    #[test]
    fn session_token_prefers_the_header() {
        let both = head("GET", "/?X-Amz-Security-Token=q", &[("x-amz-security-token", "h")]);
        assert_eq!(both.session_token(), "h");
        assert_eq!(head("GET", "/?X-Amz-Security-Token=q", &[]).session_token(), "q");
    }
}
