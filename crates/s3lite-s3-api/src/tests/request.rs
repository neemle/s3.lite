//! One request of a test: built, signed (SigV4 in the header, streaming or presigned, SigV2 in the header or presigned) or
//! anonymous, and sent through the whole stack.
use super::gateway::{Gateway, ROOT_ACCESS, ROOT_SECRET};
use axum::body::Body;
use base64::Engine as _;
use bytes::Bytes;
use http::{HeaderMap, Method, StatusCode};
use super::signer::{
    encode_path, encode_query_value, pre_sign_v2, pre_sign_v4, sign_v2, sign_v4_with, streaming_sign_v4, SignParams, SignRequest, StreamingChunker,
};
use s3lite_time::Timestamp;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

pub(crate) const HOST: &str = "localhost:9000";
pub(crate) const REGION: &str = "us-east-1";

#[derive(Clone)]
pub(crate) enum Auth {
    Root,
    User { access_key: String, secret_key: String },
    Anonymous,
}

/// How the request is signed.
#[derive(Clone)]
pub(crate) enum Signing {
    /// SigV4 in the Authorization header over the SHA-256 of the body.
    Header,
    /// SigV4 streaming (aws-chunked) with chunks of this size; `tamper` flips a bit of the first chunk after it was signed.
    Streaming { chunk: usize, tamper: bool },
    /// SigV4 streaming with an unsigned payload and the given trailing headers.
    UnsignedTrailer { trailer: Vec<(String, String)> },
    /// SigV4 in the query string, valid for this many seconds.
    Presigned { expires: i64 },
    /// SigV2 in the Authorization header.
    V2,
    /// SigV2 in the query string, valid for this many seconds.
    V2Presigned { expires: i64 },
}

pub(crate) struct Req {
    method: Method,
    path: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    auth: Auth,
    signing: Signing,
    md5: bool,
    region: String,
    host: String,
    /// Seconds added to the time the request is signed at.
    skew: i64,
    /// The Content-Length the request declares (`Some(None)`: none), whatever the body is.
    length: Option<Option<String>>,
}

impl Req {
    /// `target` is `bucket` or `bucket/key` (the key unencoded; the leading slash is added).
    pub(crate) fn new(method: Method, target: &str) -> Req {
        Req {
            method,
            path: format!("/{target}"),
            query: Vec::new(),
            headers: Vec::new(),
            body: Vec::new(),
            auth: Auth::Root,
            signing: Signing::Header,
            md5: false,
            region: REGION.to_string(),
            host: HOST.to_string(),
            skew: 0,
            length: None,
        }
    }

    pub(crate) fn get(target: &str) -> Req {
        Req::new(Method::GET, target)
    }

    pub(crate) fn put(target: &str) -> Req {
        Req::new(Method::PUT, target)
    }

    pub(crate) fn head(target: &str) -> Req {
        Req::new(Method::HEAD, target)
    }

    pub(crate) fn delete(target: &str) -> Req {
        Req::new(Method::DELETE, target)
    }

    pub(crate) fn post(target: &str) -> Req {
        Req::new(Method::POST, target)
    }

    pub(crate) fn options(target: &str) -> Req {
        Req::new(Method::OPTIONS, target)
    }

    pub(crate) fn query(mut self, name: &str, value: &str) -> Req {
        self.query.push((name.to_string(), value.to_string()));
        self
    }

    pub(crate) fn header(mut self, name: &str, value: &str) -> Req {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub(crate) fn body(mut self, body: impl Into<Vec<u8>>) -> Req {
        self.body = body.into();
        self
    }

    /// Declares the MD5 of the body (the configuration documents need it).
    pub(crate) fn with_md5(mut self) -> Req {
        self.md5 = true;
        self
    }

    /// The region the signature names.
    pub(crate) fn region(mut self, region: &str) -> Req {
        self.region = region.to_string();
        self
    }

    /// The length the request declares in its Content-Length (`None`: no such header), whatever its body is.
    pub(crate) fn length(mut self, declared: Option<&str>) -> Req {
        self.length = Some(declared.map(str::to_string));
        self
    }

    /// The Host header (virtual-host style addressing names the bucket in it).
    pub(crate) fn host(mut self, host: &str) -> Req {
        self.host = host.to_string();
        self
    }

    /// The request is signed at the current time plus `seconds`.
    pub(crate) fn skewed(mut self, seconds: i64) -> Req {
        self.skew = seconds;
        self
    }

    pub(crate) fn auth(mut self, auth: Auth) -> Req {
        self.auth = auth;
        self
    }

    pub(crate) fn signing(mut self, signing: Signing) -> Req {
        self.signing = signing;
        self
    }

    pub(crate) fn anonymous(self) -> Req {
        self.auth(Auth::Anonymous)
    }

    pub(crate) fn user(self, access_key: &str, secret_key: &str) -> Req {
        self.auth(Auth::User { access_key: access_key.to_string(), secret_key: secret_key.to_string() })
    }

    fn credentials(&self) -> (&str, &str) {
        match &self.auth {
            Auth::Root => (ROOT_ACCESS, ROOT_SECRET),
            Auth::User { access_key, secret_key } => (access_key.as_str(), secret_key.as_str()),
            Auth::Anonymous => ("", ""),
        }
    }

    /// The request as it goes on the wire: the URI, the headers and the body, signed as asked.
    fn wire(&self) -> (String, Vec<(String, String)>, Vec<u8>) {
        let (access_key, secret_key) = self.credentials();
        let path = encode_path(&self.path);
        let mut headers = self.headers.clone();
        if self.md5 {
            headers.push(("Content-MD5".to_string(), base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(&self.body))));
        }
        let mut sign = SignRequest { method: self.method.to_string(), host: self.host.clone(), path: path.clone(), query: self.query.clone(), headers };
        let params = SignParams::new(access_key, secret_key, "", &self.region);
        let now = Timestamp::from_unix(Timestamp::now().unix() + self.skew, 0).expect("a valid time");
        let mut body = self.body.clone();
        match &self.signing {
            Signing::Header if access_key.is_empty() => {}
            Signing::Header => {
                let hash = match sign.header("x-amz-content-sha256") {
                    Some(declared) => declared.to_string(),
                    None => {
                        let hash = hex::encode(Sha256::digest(&self.body));
                        sign.set_header("X-Amz-Content-Sha256", &hash);
                        hash
                    }
                };
                sign_v4_with(&mut sign, &params, "s3", &hash, now);
            }
            Signing::Streaming { chunk, tamper } => {
                sign.set_header("Content-Encoding", "aws-chunked");
                sign.set_header("X-Amz-Decoded-Content-Length", &self.body.len().to_string());
                let seed = streaming_sign_v4(&mut sign, &params, now.clone());
                let mut chunker = StreamingChunker::new(secret_key, &self.region, now, &seed);
                body = Vec::new();
                for piece in self.body.chunks(*chunk) {
                    body.extend(chunker.chunk(piece));
                }
                body.extend(chunker.chunk(&[]));
                if *tamper {
                    let first = body.windows(2).position(|pair| pair == b"\r\n").expect("a chunk header") + 2;
                    body[first] ^= 1;
                }
            }
            Signing::UnsignedTrailer { trailer } => {
                sign.set_header("Content-Encoding", "aws-chunked");
                sign.set_header("X-Amz-Decoded-Content-Length", &self.body.len().to_string());
                sign.set_header("X-Amz-Trailer", &trailer.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(","));
                sign.set_header("X-Amz-Content-Sha256", "STREAMING-UNSIGNED-PAYLOAD-TRAILER");
                sign_v4_with(&mut sign, &params, "s3", "STREAMING-UNSIGNED-PAYLOAD-TRAILER", now);
                body = format!("{:x}\r\n", self.body.len()).into_bytes();
                body.extend_from_slice(&self.body);
                body.extend_from_slice(b"\r\n0\r\n");
                for (name, value) in trailer {
                    body.extend_from_slice(format!("{name}:{value}\r\n").as_bytes());
                }
                body.extend_from_slice(b"\r\n");
            }
            Signing::Presigned { expires } => {
                sign.query = pre_sign_v4(&sign, &params, *expires, now);
            }
            Signing::V2 => {
                sign_v2(&mut sign, &self.path, access_key, secret_key, now);
            }
            Signing::V2Presigned { expires } => {
                sign.query = pre_sign_v2(&sign, &self.path, access_key, secret_key, now.unix() + *expires);
            }
        }
        let query: Vec<String> = sign.query.iter().map(|(name, value)| format!("{}={}", encode_query_value(name), encode_query_value(value))).collect();
        let uri = if query.is_empty() { path } else { format!("{path}?{}", query.join("&")) };
        (uri, sign.headers, body)
    }

    /// The request as it goes on the wire, for a client of the test's own: the method, the URI with its query, the headers (the Host
    /// header among them) and the body.
    pub(crate) fn on_the_wire(self) -> (String, String, Vec<(String, String)>, Vec<u8>) {
        let (uri, mut headers, body) = self.wire();
        headers.push(("Host".to_string(), self.host.clone()));
        headers.push(("Content-Length".to_string(), body.len().to_string()));
        (self.method.to_string(), uri, headers, body)
    }

    /// Signs and sends the request.
    pub(crate) async fn send(self, gateway: &Gateway) -> Reply {
        let (uri, headers, body) = self.wire();
        let mut builder = http::Request::builder().method(self.method.clone()).uri(uri).header(http::header::HOST, &self.host);
        for (name, value) in &headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        match &self.length {
            Some(Some(declared)) => builder = builder.header(http::header::CONTENT_LENGTH, declared.as_str()),
            Some(None) => {}
            None if !body.is_empty() || self.method == Method::PUT || self.method == Method::POST => builder = builder.header(http::header::CONTENT_LENGTH, body.len()),
            None => {}
        }
        let request = builder.body(Body::from(body)).expect("request");
        let response = gateway.stack.clone().oneshot(request).await.expect("the stack never fails");
        let (head, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 1 << 28).await.expect("response body");
        Reply { status: head.status, headers: head.headers, body }
    }
}

pub(crate) struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Reply {
    /// The status and the body, for the message of a failed assertion.
    pub(crate) fn shown(&self) -> String {
        format!("{} {}", self.status, self.text())
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub(crate) fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or("")
    }

    /// The text of the first `<tag>..</tag>` element of the document.
    pub(crate) fn element(&self, tag: &str) -> Option<String> {
        let text = self.text();
        let open = format!("<{tag}");
        let at = text.match_indices(&open).map(|(at, _)| at).find(|at| matches!(text.as_bytes().get(at + open.len()), Some(b'>' | b' ')))?;
        let start = text[at..].find('>')? + at + 1;
        let end = text[start..].find(&format!("</{tag}>"))? + start;
        Some(text[start..end].to_string())
    }

    pub(crate) fn error_code(&self) -> String {
        self.element("Code").unwrap_or_default()
    }
}
