//! The head of a request as plain data: method, target, headers, host, peer address, TLS flag. It is what the policy
//! condition values and the signature checks of the admin, KMS and STS surfaces read of a request, so they need no
//! net/http-style request (`vendor::net_http::Request`): the S3 front and the REST kit build it from the `http` types of
//! their own request.
//!
//! The authorization helpers of the S3 adapter that still take the shim request go through [`ReqHead::from_shim`]; the node
//! proxy, which forwards the shim request, is reached from [`ReqHead::to_shim`] by the entry points of `auth_head`. The
//! signature of a request is verified by `sigv4_verify` (admin, STS) and by s3s (S3), neither reads the shim request.
use super::super::*;
use crate::prelude::*;
use crate::internal::handlers;
use crate::internal::http as xhttp;
use crate::vendor::net_http as nh;
use crate::vendor::net_textproto::HeaderValueBytes;
use ::http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use s3lite_ctx::Ctx;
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
    form: url::Values,
    query_ok: bool,
}

impl ReqHead {
    /// The head of a request with the parts of its HTTP message.
    pub fn new(method: &Method, uri: &Uri, headers: &HeaderMap, remote_addr: &str, secure: bool) -> ReqHead {
        let target = uri.path_and_query().map_or("/", |p| p.as_str()).to_string();
        let host = match headers.get(::http::header::HOST).and_then(|v| v.to_str().ok()) {
            Some(host) if !host.is_empty() => host.to_string(),
            _ => uri.authority().map(|a| a.as_str().to_string()).unwrap_or_default(),
        };
        let declared = headers.get(::http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok());
        let content_length = declared.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
        let (form, err) = url::ParseQueryPartial(uri.query().unwrap_or_default());
        ReqHead { method: method.clone(), target, headers: headers.clone(), host, remote_addr: remote_addr.to_string(), secure, content_length, form, query_ok: err.is_none() }
    }

    /// The head of a request that is only known as the shim request (the helpers of the old S3 stack): its form values are
    /// the ones the shim carries, the query when it carries none.
    pub fn from_shim(r: &nh::Request) -> ReqHead {
        let pairs = r.Header.iter().flat_map(|(name, values)| values.iter().map(move |value| (name, value)));
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            if let (Ok(name), Ok(value)) = (HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()), HeaderValue::from_bytes(&HeaderValueBytes(value))) {
                headers.append(name, value);
            }
        }
        let (queried, err) = url::ParseQueryPartial(&r.URL.RawQuery);
        let form = if r.Form.is_empty() { queried } else { r.Form.clone() };
        let target = if r.RequestURI.is_empty() { r.URL.RequestURI() } else { r.RequestURI.clone() };
        let method = Method::from_bytes(r.Method.as_bytes()).unwrap_or(Method::GET);
        let content_length = r.ContentLength;
        ReqHead { method, target, headers, host: r.Host.clone(), remote_addr: r.RemoteAddr.clone(), secure: r.TLS.is_some(), content_length, form, query_ok: err.is_none() }
    }

    /// The declared body length of the request (the REST kit knows it better than the header says).
    pub fn with_content_length(mut self, content_length: i64) -> ReqHead {
        self.content_length = content_length;
        self
    }

    /// The first value of a header as text ("" when it is absent or not text).
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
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

    /// The headers the way the policy code reads them: canonical names, one entry per name with all its values.
    pub fn go_header(&self) -> nh::Header {
        let mut header = nh::Header::new();
        for (name, value) in &self.headers {
            header.AddBytes(name.as_str(), value.as_bytes());
        }
        header
    }

    /// The type of the authorization the request carries.
    pub fn auth_type(&self) -> authType {
        self.auth_type_of(&self.go_header())
    }

    /// The type of the authorization, given the headers of the request as `go_header` makes them.
    pub fn auth_type_of(&self, header: &nh::Header) -> authType {
        classifyAuthType(self.method.as_str(), header, self.query_ok.then_some(&self.form))
    }

    /// The session token of the request: the header, else the query parameter.
    pub fn session_token(&self) -> String {
        match self.header(xhttp::AmzSecurityToken) {
            "" => self.form.Get(xhttp::AmzSecurityToken),
            token => token.to_string(),
        }
    }

    /// The address of the client as the logs name it: the one the forwarding headers claim when they are trusted, else the
    /// peer (an IPv6 address in brackets).
    pub fn source_ip(&self) -> String {
        handlers::GetSourceIP(&nh::Request { Header: self.go_header(), RemoteAddr: self.remote_addr.clone(), ..Default::default() })
    }

    /// The request as the node proxy forwards it (head only) with the context of the call.
    pub fn to_shim(&self, ctx: &Ctx) -> nh::Request {
        let mut url = url::ParseRequestURI(&self.target).unwrap_or_default();
        url.Host = self.host.clone();
        let mut r = nh::Request::new(self.method.as_str(), url);
        for (name, value) in &self.headers {
            r.Header.AddBytes(name.as_str(), value.as_bytes());
        }
        r.Host = self.host.clone();
        r.RequestURI = self.target.clone();
        r.RemoteAddr = self.remote_addr.clone();
        r.ContentLength = self.content_length;
        r.SetContext(ctx.clone());
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(method: &str, target: &str, headers: &[(&str, &str)]) -> ReqHead {
        let mut map = HeaderMap::new();
        for (k, v) in headers {
            map.append(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        ReqHead::new(&method, &target.parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", false)
    }

    #[test]
    fn head_reads_target_host_and_query() {
        let h = head("GET", "/b/k?versionId=7&prefix=a%2Fb", &[("host", "s3.example:9000")]);
        assert_eq!((h.path(), h.raw_query(), h.host.as_str()), ("/b/k", "versionId=7&prefix=a%2Fb", "s3.example:9000"));
        assert_eq!((h.form().Get("versionId"), h.form().Get("prefix")), ("7".to_string(), "a/b".to_string()));
    }

    #[test]
    fn shim_round_trip_keeps_headers_and_form() {
        let h = head("PUT", "/b/k?x=1", &[("host", "h"), ("x-amz-meta-a", "v1"), ("x-amz-meta-a", "v2"), ("content-length", "5")]);
        let back = ReqHead::from_shim(&h.to_shim(&Ctx::background()));
        assert_eq!(back.headers.get_all("x-amz-meta-a").iter().count(), 2);
        assert_eq!((back.method.as_str(), back.content_length, back.form().Get("x")), ("PUT", 5, "1".to_string()));
    }

    #[test]
    fn session_token_prefers_the_header() {
        let both = head("GET", "/?X-Amz-Security-Token=q", &[("x-amz-security-token", "h")]);
        assert_eq!(both.session_token(), "h");
        assert_eq!(head("GET", "/?X-Amz-Security-Token=q", &[]).session_token(), "q");
    }
}
