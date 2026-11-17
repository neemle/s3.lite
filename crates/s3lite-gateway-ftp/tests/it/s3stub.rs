//! A tiny in-memory S3 endpoint on a loopback port: the gateways are S3 clients of the server's own listener, so the
//! contract tests answer them here and record who called (the access key of the signature, X-Forwarded-For).
#![allow(dead_code)]
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::sync::Arc;

const XMLNS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

/// One recorded request.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub target: String,
    pub access_key: String,
    pub forwarded_for: String,
    pub session_token: String,
}

#[derive(Default)]
pub struct State {
    pub buckets: BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    pub seen: Vec<Seen>,
    uploads: HashMap<String, (String, String, BTreeMap<u32, Vec<u8>>)>,
    next_upload: u32,
}

#[derive(Clone)]
pub struct S3Stub {
    pub port: u16,
    pub state: Arc<Mutex<State>>,
}

impl S3Stub {
    pub async fn start() -> S3Stub {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind stub");
        let port = listener.local_addr().expect("addr").port();
        let state = Arc::new(Mutex::new(State::default()));
        let st = state.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { continue };
                let st = st.clone();
                tokio::spawn(async move {
                    let svc = service_fn(move |req| {
                        let st = st.clone();
                        async move { Ok::<_, Infallible>(handle(st, req).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), svc).await;
                });
            }
        });
        S3Stub { port, state }
    }

    /// start_on_thread runs the stub on a runtime of its own thread (callable from any context, also inside a
    /// `#[tokio::test]`, whose runtime ends with the test).
    pub fn start_on_thread() -> S3Stub {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime");
            rt.block_on(async move {
                let stub = S3Stub::start().await;
                tx.send(stub).expect("send stub");
                std::future::pending::<()>().await;
            });
        });
        rx.recv().expect("stub started")
    }

    pub fn put(&self, bucket: &str, key: &str, data: &[u8]) {
        self.state.lock().buckets.entry(bucket.to_string()).or_default().insert(key.to_string(), data.to_vec());
    }
    pub fn get(&self, bucket: &str, key: &str) -> Option<Vec<u8>> {
        self.state.lock().buckets.get(bucket).and_then(|b| b.get(key)).cloned()
    }
    pub fn has_bucket(&self, bucket: &str) -> bool {
        self.state.lock().buckets.contains_key(bucket)
    }
    pub fn requests_for(&self, bucket_prefix: &str) -> Vec<Seen> {
        self.state.lock().seen.iter().filter(|s| s.target.starts_with(&format!("/{bucket_prefix}"))).cloned().collect()
    }
}

fn pct_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| match p.split_once('=') {
        Some((k, v)) => (pct_decode(k), pct_decode(&v.replace('+', "%20"))),
        None => (pct_decode(p), String::new()),
    }).collect()
}

fn xml(status: u16, body: String) -> Response<Full<Bytes>> {
    Response::builder().status(status).header("Content-Type", "application/xml").body(Full::new(Bytes::from(body))).expect("response")
}

fn s3_error(status: u16, code: &str, msg: &str, resource: &str) -> Response<Full<Bytes>> {
    xml(status, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{msg}</Message><Resource>{resource}</Resource><RequestId>1</RequestId></Error>"))
}

fn empty(status: u16) -> Response<Full<Bytes>> {
    Response::builder().status(status).body(Full::new(Bytes::new())).expect("response")
}

/// decode_aws_chunked unwraps the `STREAMING-*` signed body (hex size, chunk signature, data, CRLF ...).
fn decode_aws_chunked(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let Some(nl) = raw[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let head = String::from_utf8_lossy(&raw[i..i + nl]).to_string();
        let size = usize::from_str_radix(head.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        i += nl + 2;
        if size == 0 {
            break;
        }
        out.extend_from_slice(&raw[i..(i + size).min(raw.len())]);
        i += size + 2;
    }
    out
}

fn access_key(req: &Request<Incoming>) -> String {
    let auth = req.headers().get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
    auth.split("Credential=").nth(1).and_then(|c| c.split('/').next()).unwrap_or("").to_string()
}

fn header(req: &Request<Incoming>, name: &str) -> String {
    req.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

async fn handle(st: Arc<Mutex<State>>, req: Request<Incoming>) -> Response<Full<Bytes>> {
    let method = req.method().clone();
    let target = req.uri().path_and_query().map(std::string::ToString::to_string).unwrap_or_default();
    let (path, query) = match req.uri().path_and_query() {
        Some(pq) => (pct_decode(pq.path()), parse_query(pq.query().unwrap_or(""))),
        None => (String::new(), HashMap::new()),
    };
    st.lock().seen.push(Seen {
        method: method.to_string(),
        target: target.clone(),
        access_key: access_key(&req),
        forwarded_for: header(&req, "x-forwarded-for"),
        session_token: header(&req, "x-amz-security-token"),
    });
    let streaming = header(&req, "x-amz-content-sha256").starts_with("STREAMING-") || header(&req, "content-encoding").contains("aws-chunked");
    let range = header(&req, "range");
    let body = req.into_body().collect().await.map(|b| b.to_bytes().to_vec()).unwrap_or_default();
    let body = if streaming { decode_aws_chunked(&body) } else { body };
    let trimmed = path.trim_start_matches('/');
    let (bucket, key) = match trimmed.split_once('/') {
        Some((b, k)) => (b.to_string(), k.to_string()),
        None => (trimmed.to_string(), String::new()),
    };
    route(&st, method, &bucket, &key, &query, &range, body, &path)
}

#[expect(clippy::too_many_arguments, reason = "the stub takes the request already split into its parts")]
fn route(st: &Arc<Mutex<State>>, method: Method, bucket: &str, key: &str, query: &HashMap<String, String>, range: &str, body: Vec<u8>, path: &str) -> Response<Full<Bytes>> {
    let mut s = st.lock();
    if bucket.is_empty() {
        let items: String = s.buckets.keys().map(|b| format!("<Bucket><Name>{b}</Name><CreationDate>2024-01-01T00:00:00.000Z</CreationDate></Bucket>")).collect();
        return xml(200, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListAllMyBucketsResult xmlns=\"{XMLNS}\"><Owner><ID>o</ID><DisplayName>o</DisplayName></Owner><Buckets>{items}</Buckets></ListAllMyBucketsResult>"));
    }
    if key.is_empty() {
        return bucket_route(&mut s, method, bucket, query, body, path);
    }
    object_route(&mut s, method, bucket, key, query, range, body, path)
}

fn bucket_route(s: &mut State, method: Method, bucket: &str, query: &HashMap<String, String>, body: Vec<u8>, path: &str) -> Response<Full<Bytes>> {
    let exists = s.buckets.contains_key(bucket);
    if query.contains_key("location") {
        return xml(200, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><LocationConstraint xmlns=\"{XMLNS}\">us-east-1</LocationConstraint>"));
    }
    match method {
        Method::HEAD => empty(if exists { 200 } else { 404 }),
        Method::PUT => {
            if exists {
                return s3_error(409, "BucketAlreadyOwnedByYou", "already yours", path);
            }
            s.buckets.insert(bucket.to_string(), BTreeMap::new());
            empty(200)
        }
        Method::DELETE => match s.buckets.get(bucket) {
            None => s3_error(404, "NoSuchBucket", "no such bucket", path),
            Some(o) if !o.is_empty() => s3_error(409, "BucketNotEmpty", "bucket not empty", path),
            Some(_) => {
                s.buckets.remove(bucket);
                empty(204)
            }
        },
        Method::GET if exists => list_objects(s, bucket, query),
        Method::GET => s3_error(404, "NoSuchBucket", "no such bucket", path),
        Method::POST if query.contains_key("delete") => {
            let text = String::from_utf8_lossy(&body).to_string();
            let objs = s.buckets.entry(bucket.to_string()).or_default();
            for k in text.split("<Key>").skip(1).filter_map(|p| p.split("</Key>").next()) {
                objs.remove(k);
            }
            xml(200, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><DeleteResult xmlns=\"{XMLNS}\"></DeleteResult>"))
        }
        _ => s3_error(405, "MethodNotAllowed", "method not allowed", path),
    }
}

fn list_objects(s: &State, bucket: &str, query: &HashMap<String, String>) -> Response<Full<Bytes>> {
    let prefix = query.get("prefix").cloned().unwrap_or_default();
    let delimiter = query.get("delimiter").cloned().unwrap_or_default();
    let mut contents = String::new();
    let mut prefixes: Vec<String> = Vec::new();
    for (k, v) in s.buckets.get(bucket).into_iter().flatten().filter(|(k, _)| k.starts_with(&prefix)) {
        let rest = &k[prefix.len()..];
        if !delimiter.is_empty()
            && let Some(i) = rest.find(&delimiter) {
                let p = format!("{prefix}{}", &rest[..i + delimiter.len()]);
                if !prefixes.contains(&p) {
                    prefixes.push(p);
                }
                continue;
            }
        contents.push_str(&format!("<Contents><Key>{k}</Key><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;etag&quot;</ETag><Size>{}</Size><StorageClass>STANDARD</StorageClass></Contents>", v.len()));
    }
    let common: String = prefixes.iter().map(|p| format!("<CommonPrefixes><Prefix>{p}</Prefix></CommonPrefixes>")).collect();
    xml(200, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"{XMLNS}\"><Name>{bucket}</Name><Prefix>{prefix}</Prefix><KeyCount>0</KeyCount><MaxKeys>1000</MaxKeys><Delimiter>{delimiter}</Delimiter><IsTruncated>false</IsTruncated>{contents}{common}</ListBucketResult>"))
}

#[expect(clippy::too_many_arguments, reason = "the stub takes the request already split into its parts")]
fn object_route(s: &mut State, method: Method, bucket: &str, key: &str, query: &HashMap<String, String>, range: &str, body: Vec<u8>, path: &str) -> Response<Full<Bytes>> {
    if !s.buckets.contains_key(bucket) {
        return if method == Method::HEAD { empty(404) } else { s3_error(404, "NoSuchBucket", "no such bucket", path) };
    }
    if method == Method::POST && query.contains_key("uploads") {
        s.next_upload += 1;
        let id = format!("upload-{}", s.next_upload);
        s.uploads.insert(id.clone(), (bucket.to_string(), key.to_string(), BTreeMap::new()));
        return xml(200, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><InitiateMultipartUploadResult xmlns=\"{XMLNS}\"><Bucket>{bucket}</Bucket><Key>{key}</Key><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"));
    }
    if let Some(id) = query.get("uploadId") {
        return multipart_route(s, method, bucket, key, id, query, body);
    }
    match method {
        Method::PUT => {
            s.buckets.get_mut(bucket).expect("bucket").insert(key.to_string(), body);
            Response::builder().status(200).header("ETag", "\"etag\"").body(Full::new(Bytes::new())).expect("response")
        }
        Method::DELETE => {
            s.buckets.get_mut(bucket).expect("bucket").remove(key);
            empty(204)
        }
        Method::HEAD | Method::GET => match s.buckets.get(bucket).and_then(|o| o.get(key)) {
            None if method == Method::HEAD => empty(404),
            None => s3_error(404, "NoSuchKey", "The specified key does not exist.", path),
            Some(data) => {
                let (status, slice, content_range) = apply_range(data, range);
                let mut b = Response::builder()
                    .status(status)
                    .header("ETag", "\"etag\"")
                    .header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT")
                    .header("Content-Type", "application/octet-stream")
                    .header("Accept-Ranges", "bytes");
                if let Some(cr) = content_range {
                    b = b.header("Content-Range", cr);
                }
                if method == Method::HEAD {
                    b = b.header("Content-Length", slice.len().to_string());
                    return b.body(Full::new(Bytes::new())).expect("response");
                }
                b.body(Full::new(Bytes::from(slice))).expect("response")
            }
        },
        _ => s3_error(405, "MethodNotAllowed", "method not allowed", path),
    }
}

fn apply_range(data: &[u8], range: &str) -> (StatusCode, Vec<u8>, Option<String>) {
    let Some(spec) = range.strip_prefix("bytes=") else { return (StatusCode::OK, data.to_vec(), None) };
    let (a, b) = spec.split_once('-').unwrap_or((spec, ""));
    let start: usize = a.parse().unwrap_or(0).min(data.len());
    let end: usize = b.parse::<usize>().map(|e| (e + 1).min(data.len())).unwrap_or(data.len());
    (StatusCode::PARTIAL_CONTENT, data[start..end.max(start)].to_vec(), Some(format!("bytes {start}-{}/{}", end.saturating_sub(1), data.len())))
}

fn multipart_route(s: &mut State, method: Method, bucket: &str, key: &str, id: &str, query: &HashMap<String, String>, body: Vec<u8>) -> Response<Full<Bytes>> {
    match method {
        Method::PUT => {
            let n: u32 = query.get("partNumber").and_then(|p| p.parse().ok()).unwrap_or(1);
            if let Some(u) = s.uploads.get_mut(id) {
                u.2.insert(n, body);
            }
            Response::builder().status(200).header("ETag", format!("\"part{n}\"")).body(Full::new(Bytes::new())).expect("response")
        }
        Method::POST => {
            let Some((_, _, parts)) = s.uploads.remove(id) else { return s3_error(404, "NoSuchUpload", "no such upload", key) };
            let data: Vec<u8> = parts.into_values().flatten().collect();
            s.buckets.get_mut(bucket).expect("bucket").insert(key.to_string(), data);
            xml(200, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><CompleteMultipartUploadResult xmlns=\"{XMLNS}\"><Location>l</Location><Bucket>{bucket}</Bucket><Key>{key}</Key><ETag>&quot;multi&quot;</ETag></CompleteMultipartUploadResult>"))
        }
        Method::DELETE => {
            s.uploads.remove(id);
            empty(204)
        }
        _ => s3_error(405, "MethodNotAllowed", "method not allowed", key),
    }
}
