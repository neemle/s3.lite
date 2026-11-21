//! A small in-memory S3 behind a loopback HTTP/1.1 listener, for tests of code that talks to a remote S3 endpoint (batch
//! replication, tiering). Buckets (with or without versioning), versions and delete markers, tags, metadata, multipart
//! objects (read by part number), ranges, conditional reads, ListObjectsV2 and the versions listing, multipart uploads,
//! and a recording of every request. Signatures are not checked. A rule makes a matching request fail.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// One request as the server received it. Header names are lower-cased.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    /// The path without the query, still percent encoded.
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(key, _)| *key == name).map(|(_, value)| value.as_str())
    }

    pub fn query_value(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    pub fn has_query(&self, name: &str) -> bool {
        self.query.iter().any(|(key, _)| key == name)
    }
}

/// A version of an object: its data (as parts for a multipart object) and what a read reports about it.
#[derive(Debug, Clone, Default)]
pub struct StoredVersion {
    pub version_id: String,
    pub parts: Vec<Vec<u8>>,
    pub delete_marker: bool,
    pub content_type: String,
    /// Response headers of the version (`x-amz-meta-*`, `x-amz-object-lock-*`, `content-encoding`, ...).
    pub headers: Vec<(String, String)>,
    /// The tags as the encoded text `a=b&c=d`.
    pub tags: String,
    pub modified_unix: i64,
    /// An ETag to report instead of the fingerprint of the data.
    pub etag_override: Option<String>,
}

impl StoredVersion {
    pub fn data(&self) -> Vec<u8> {
        self.parts.concat()
    }

    pub fn etag(&self) -> String {
        if let Some(etag) = &self.etag_override {
            return etag.clone();
        }
        let digest = fingerprint(&self.data());
        if self.parts.len() > 1 { format!("{digest}-{}", self.parts.len()) } else { digest }
    }
}

/// What a test stores: the builder of a [`StoredVersion`].
pub struct ObjectSpec(StoredVersion);

impl ObjectSpec {
    pub fn new(data: &[u8]) -> ObjectSpec {
        ObjectSpec(StoredVersion { parts: vec![data.to_vec()], content_type: "application/octet-stream".into(), modified_unix: 1_700_000_000, ..Default::default() })
    }

    /// A multipart object: the ETag names the number of parts and a read by part number returns that part.
    pub fn multipart(parts: &[&[u8]]) -> ObjectSpec {
        ObjectSpec(StoredVersion { parts: parts.iter().map(|part| part.to_vec()).collect(), content_type: "application/octet-stream".into(), modified_unix: 1_700_000_000, ..Default::default() })
    }

    pub fn delete_marker() -> ObjectSpec {
        ObjectSpec(StoredVersion { delete_marker: true, modified_unix: 1_700_000_000, ..Default::default() })
    }

    pub fn version(mut self, version_id: &str) -> ObjectSpec {
        self.0.version_id = version_id.to_string();
        self
    }

    pub fn header(mut self, name: &str, value: &str) -> ObjectSpec {
        self.0.headers.push((name.to_ascii_lowercase(), value.to_string()));
        self
    }

    pub fn tags(mut self, encoded: &str) -> ObjectSpec {
        self.0.tags = encoded.to_string();
        self
    }

    pub fn content_type(mut self, content_type: &str) -> ObjectSpec {
        self.0.content_type = content_type.to_string();
        self
    }

    pub fn etag(mut self, etag: &str) -> ObjectSpec {
        self.0.etag_override = Some(etag.to_string());
        self
    }

    pub fn modified(mut self, unix_seconds: i64) -> ObjectSpec {
        self.0.modified_unix = unix_seconds;
        self
    }
}

/// A request that fails on purpose: it matches by method, a part of the path and a query key.
#[derive(Debug, Clone)]
pub struct FailRule {
    pub method: String,
    pub path_contains: String,
    /// A query key the request has, and the value it must have when given.
    pub query: Option<(String, Option<String>)>,
    pub status: u16,
    pub code: String,
    /// How many matching requests fail; `None` for all of them.
    pub times: Option<usize>,
}

impl FailRule {
    pub fn new(method: &str, path_contains: &str, status: u16, code: &str) -> FailRule {
        FailRule { method: method.to_string(), path_contains: path_contains.to_string(), query: None, status, code: code.to_string(), times: None }
    }

    pub fn with_query(mut self, key: &str) -> FailRule {
        self.query = Some((key.to_string(), None));
        self
    }

    pub fn with_query_value(mut self, key: &str, value: &str) -> FailRule {
        self.query = Some((key.to_string(), Some(value.to_string())));
        self
    }

    pub fn times(mut self, times: usize) -> FailRule {
        self.times = Some(times);
        self
    }

    fn matches(&self, request: &Request) -> bool {
        request.method == self.method && request.path.contains(&self.path_contains) && self.query.as_ref().is_none_or(|(key, wanted)| match wanted {
                Some(wanted) => request.query_value(key) == Some(wanted.as_str()),
                None => request.has_query(key),
            })
    }
}

#[derive(Default)]
struct Bucket {
    versioned: bool,
    /// Per key, the versions newest first.
    objects: BTreeMap<String, Vec<StoredVersion>>,
}

#[derive(Default)]
struct Upload {
    parts: BTreeMap<u32, Vec<u8>>,
    content_type: String,
    headers: Vec<(String, String)>,
}

#[derive(Default)]
struct State {
    buckets: BTreeMap<String, Bucket>,
    uploads: BTreeMap<String, Upload>,
    next_id: u64,
    page_size: usize,
    rules: Vec<FailRule>,
    log: Vec<Request>,
    aborted_uploads: Vec<String>,
}

/// The running endpoint; dropping it stops the accept loop.
pub struct MemoryS3 {
    address: std::net::SocketAddr,
    state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MemoryS3 {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MemoryS3 {
    pub async fn start() -> MemoryS3 {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("address");
        let state = Arc::new(Mutex::new(State { page_size: 1000, ..Default::default() }));
        let shared = state.clone();
        let task = tokio::spawn(accept_loop(listener, shared));
        MemoryS3 { address, state, task }
    }

    /// `http://host:port`.
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn make_bucket(&self, bucket: &str, versioned: bool) {
        self.state.lock().unwrap().buckets.insert(bucket.to_string(), Bucket { versioned, objects: BTreeMap::new() });
    }

    /// Stores a version; the version id is the one of the spec, else a new one in a versioned bucket. Returns the id.
    pub fn put(&self, bucket: &str, key: &str, spec: ObjectSpec) -> String {
        let mut state = self.state.lock().unwrap();
        let mut version = spec.0;
        let versioned = state.buckets.get(bucket).expect("bucket").versioned;
        if version.version_id.is_empty() && versioned {
            state.next_id += 1;
            version.version_id = format!("version-{}", state.next_id);
        }
        let id = version.version_id.clone();
        store_version(state.buckets.get_mut(bucket).expect("bucket"), key, version);
        id
    }

    /// The newest version of a key, delete markers included.
    pub fn latest(&self, bucket: &str, key: &str) -> Option<StoredVersion> {
        self.state.lock().unwrap().buckets.get(bucket)?.objects.get(key)?.first().cloned()
    }

    /// All versions of a key, newest first.
    pub fn versions(&self, bucket: &str, key: &str) -> Vec<StoredVersion> {
        self.state.lock().unwrap().buckets.get(bucket).and_then(|found| found.objects.get(key)).cloned().unwrap_or_default()
    }

    /// The keys of a bucket.
    pub fn keys(&self, bucket: &str) -> Vec<String> {
        self.state.lock().unwrap().buckets.get(bucket).map(|found| found.objects.keys().cloned().collect()).unwrap_or_default()
    }

    pub fn requests(&self) -> Vec<Request> {
        self.state.lock().unwrap().log.clone()
    }

    /// The recorded requests with this method whose path contains `path_part`.
    pub fn requests_of(&self, method: &str, path_part: &str) -> Vec<Request> {
        self.requests().into_iter().filter(|request| request.method == method && request.path.contains(path_part)).collect()
    }

    pub fn aborted_uploads(&self) -> Vec<String> {
        self.state.lock().unwrap().aborted_uploads.clone()
    }

    pub fn fail(&self, rule: FailRule) {
        self.state.lock().unwrap().rules.push(rule);
    }
}

fn store_version(bucket: &mut Bucket, key: &str, version: StoredVersion) {
    let versions = bucket.objects.entry(key.to_string()).or_default();
    if bucket.versioned {
        versions.retain(|existing| existing.version_id != version.version_id);
    } else {
        versions.clear();
    }
    versions.insert(0, version);
}

// ---------------------------------------------------------------------------------------------------------------------
// responses

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// The length a HEAD announces.
    announce: Option<usize>,
}

impl Reply {
    fn new(status: u16) -> Reply {
        Reply { status, headers: Vec::new(), body: Vec::new(), announce: None }
    }

    fn header(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    fn body(mut self, body: Vec<u8>) -> Reply {
        self.body = body;
        self
    }

    fn xml(status: u16, document: &str) -> Reply {
        Reply::new(status).header("Content-Type", "application/xml").body(document.as_bytes().to_vec())
    }

    fn error(status: u16, code: &str, message: &str) -> Reply {
        Reply::xml(
            status,
            &format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{message}</Message><RequestId>REQUEST</RequestId><HostId>HOST</HostId></Error>"),
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the server

/// Accepts connections until the listener fails; every connection is served on a task of its own.
async fn accept_loop(listener: TcpListener, shared: Arc<Mutex<State>>) {
    loop {
        let Ok((socket, _)) = listener.accept().await else { return };
        let connection_state = shared.clone();
        tokio::spawn(async move {
            let _ = serve(socket, connection_state).await;
        });
    }
}

/// Reads up to the blank line after the head of a request; returns the head and the bytes of the body that came along.
async fn read_head(socket: &mut tokio::net::TcpStream) -> std::io::Result<Option<(String, Vec<u8>)>> {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let head_end = loop {
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position;
        }
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    Ok(Some((String::from_utf8_lossy(&buffer[..head_end]).to_string(), buffer[head_end + 4..].to_vec())))
}

/// Reads one request; `None` when the peer closed the connection before the head was complete.
async fn read_request(socket: &mut tokio::net::TcpStream) -> std::io::Result<Option<Request>> {
    let Some((head, mut body)) = read_head(socket).await? else { return Ok(None) };
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines.filter_map(|line| line.split_once(':').map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))).collect();
    let length: usize = headers.iter().find(|(name, _)| name == "content-length").and_then(|(_, value)| value.parse().ok()).unwrap_or(0);
    let mut chunk = [0u8; 16 * 1024];
    while body.len() < length {
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    let (path, raw_query) = target.split_once('?').map_or((target.clone(), String::new()), |(path, query)| (path.to_string(), query.to_string()));
    let query = raw_query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').map_or_else(|| (percent_decode(pair), String::new()), |(key, value)| (percent_decode(key), percent_decode(value))))
        .collect();
    Ok(Some(Request { method, path, query, headers, body }))
}

/// Writes the reply (without its body for a HEAD) and closes the connection.
async fn write_reply(socket: &mut tokio::net::TcpStream, method: &str, reply: Reply) -> std::io::Result<()> {
    let announced = reply.announce.unwrap_or(if method == "HEAD" { 0 } else { reply.body.len() });
    let mut out = format!("HTTP/1.1 {} Status\r\n", reply.status);
    for (name, value) in &reply.headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str(&format!("Content-Length: {announced}\r\nConnection: close\r\n\r\n"));
    socket.write_all(out.as_bytes()).await?;
    if method != "HEAD" {
        socket.write_all(&reply.body).await?;
    }
    socket.flush().await?;
    let _ = socket.shutdown().await;
    Ok(())
}

async fn serve(mut socket: tokio::net::TcpStream, state: Arc<Mutex<State>>) -> std::io::Result<()> {
    let Some(request) = read_request(&mut socket).await? else { return Ok(()) };
    let method = request.method.clone();
    let reply = handle(&state, request);
    write_reply(&mut socket, &method, reply).await
}

fn handle(state: &Arc<Mutex<State>>, request: Request) -> Reply {
    let mut state = state.lock().unwrap();
    state.log.push(request.clone());
    if let Some(index) = state.rules.iter().position(|rule| rule.matches(&request)) {
        let rule = state.rules[index].clone();
        if let Some(left) = state.rules[index].times.as_mut() {
            *left -= 1;
            if *left == 0 {
                state.rules.remove(index);
            }
        }
        return Reply::error(rule.status, &rule.code, "injected failure");
    }
    let path = percent_decode(request.path.trim_start_matches('/'));
    let (bucket, key) = path.split_once('/').map_or((path.clone(), String::new()), |(bucket, key)| (bucket.to_string(), key.to_string()));
    if !state.buckets.contains_key(&bucket) {
        return Reply::error(404, "NoSuchBucket", "The specified bucket does not exist");
    }
    if key.is_empty() {
        return bucket_level(&mut state, &request, &bucket);
    }
    object_level(&mut state, &request, &bucket, &key)
}

fn bucket_level(state: &mut State, request: &Request, bucket: &str) -> Reply {
    match request.method.as_str() {
        "GET" if request.has_query("versioning") => {
            let status = if state.buckets[bucket].versioned { "<Status>Enabled</Status>" } else { "" };
            Reply::xml(200, &format!("<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{status}</VersioningConfiguration>"))
        }
        "GET" if request.has_query("location") => Reply::xml(200, "<LocationConstraint xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"></LocationConstraint>"),
        "GET" if request.has_query("versions") => list_versions(state, request, bucket),
        "GET" => list_objects(state, request, bucket),
        "HEAD" => Reply::new(200),
        _ => Reply::error(405, "MethodNotAllowed", "unsupported by the fake"),
    }
}

fn object_level(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    match request.method.as_str() {
        "POST" if request.has_query("uploads") => start_upload(state, request, bucket, key),
        "POST" if request.has_query("uploadId") => complete_upload(state, request, bucket, key),
        "DELETE" if request.has_query("uploadId") => abort_upload(state, request),
        "PUT" if request.has_query("uploadId") && request.has_query("partNumber") => upload_part(state, request),
        "PUT" => put_object(state, request, bucket, key),
        "POST" => Reply::new(200),
        "GET" if request.has_query("tagging") => get_tagging(state, request, bucket, key),
        "GET" | "HEAD" => get_object(state, request, bucket, key),
        "DELETE" => delete_object(state, request, bucket, key),
        _ => Reply::error(405, "MethodNotAllowed", "unsupported by the fake"),
    }
}

fn start_upload(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    state.next_id += 1;
    let upload_id = format!("upload-{}", state.next_id);
    let (content_type, headers) = stored_headers(request);
    state.uploads.insert(upload_id.clone(), Upload { parts: BTreeMap::new(), content_type, headers });
    Reply::xml(200, &format!("<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{key}</Key><UploadId>{upload_id}</UploadId></InitiateMultipartUploadResult>"))
}

fn abort_upload(state: &mut State, request: &Request) -> Reply {
    let upload_id = request.query_value("uploadId").unwrap_or_default().to_string();
    state.uploads.remove(&upload_id);
    state.aborted_uploads.push(upload_id);
    Reply::new(204)
}

fn upload_part(state: &mut State, request: &Request) -> Reply {
    let number: u32 = request.query_value("partNumber").and_then(|value| value.parse().ok()).unwrap_or(0);
    let data = payload(request);
    let etag = fingerprint(&data);
    match state.uploads.get_mut(request.query_value("uploadId").unwrap_or_default()) {
        Some(upload) => {
            upload.parts.insert(number, data);
            Reply::new(200).header("ETag", &format!("\"{etag}\""))
        }
        None => Reply::error(404, "NoSuchUpload", "no such upload"),
    }
}

/// The content type and the headers a read of the object reports, from the headers of the request that stores it.
fn stored_headers(request: &Request) -> (String, Vec<(String, String)>) {
    let kept = |name: &str| {
        name.starts_with("x-amz-meta-")
            || name.starts_with("x-amz-object-lock-")
            || matches!(name, "content-encoding" | "cache-control" | "content-disposition" | "content-language" | "expires" | "x-amz-storage-class")
    };
    let headers = request
        .headers
        .iter()
        .filter(|(name, _)| kept(name))
        .filter_map(|(name, value)| {
            if name != "content-encoding" {
                return Some((name.clone(), value.clone()));
            }
            // the framing of a signed streaming upload is not an encoding of the object
            let encoding = value.replace("aws-chunked,", "").replace("aws-chunked", "");
            (!encoding.is_empty()).then(|| (name.clone(), encoding))
        })
        .collect();
    (request.header("content-type").unwrap_or("application/octet-stream").to_string(), headers)
}

fn put_object(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    let data = payload(request);
    let (content_type, headers) = stored_headers(request);
    state.next_id += 1;
    let version_id = if state.buckets[bucket].versioned { format!("version-{}", state.next_id) } else { String::new() };
    let version = StoredVersion {
        version_id: version_id.clone(),
        parts: vec![data],
        delete_marker: false,
        content_type,
        headers,
        tags: request.header("x-amz-tagging").unwrap_or_default().to_string(),
        modified_unix: 1_700_000_000,
        // a replication request keeps the ETag of its source, as the servers do
        etag_override: request.header("x-minio-source-etag").map(str::to_string),
        ..Default::default()
    };
    let etag = version.etag();
    store_version(state.buckets.get_mut(bucket).expect("bucket"), key, version);
    let reply = Reply::new(200).header("ETag", &format!("\"{etag}\""));
    if version_id.is_empty() { reply } else { reply.header("x-amz-version-id", &version_id) }
}

fn complete_upload(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    let upload_id = request.query_value("uploadId").unwrap_or_default().to_string();
    let body = String::from_utf8_lossy(&request.body).to_string();
    let order: Vec<u32> = xml_values(&body, "PartNumber").iter().filter_map(|number| number.parse().ok()).collect();
    let Some(upload) = state.uploads.remove(&upload_id) else {
        return Reply::error(404, "NoSuchUpload", "no such upload");
    };
    let mut parts = Vec::new();
    for number in &order {
        match upload.parts.get(number) {
            Some(part) => parts.push(part.clone()),
            None => return Reply::error(400, "InvalidPart", "a part is missing"),
        }
    }
    state.next_id += 1;
    let version_id = if state.buckets[bucket].versioned { format!("version-{}", state.next_id) } else { String::new() };
    let version = StoredVersion { version_id: version_id.clone(), parts, content_type: upload.content_type, headers: upload.headers, modified_unix: 1_700_000_000, ..Default::default() };
    let etag = version.etag();
    store_version(state.buckets.get_mut(bucket).expect("bucket"), key, version);
    let reply = Reply::xml(
        200,
        &format!("<CompleteMultipartUploadResult><Location>http://fake/{bucket}/{key}</Location><Bucket>{bucket}</Bucket><Key>{key}</Key><ETag>&quot;{etag}&quot;</ETag></CompleteMultipartUploadResult>"),
    );
    if version_id.is_empty() { reply } else { reply.header("x-amz-version-id", &version_id) }
}

fn find_version<'a>(state: &'a State, bucket: &str, key: &str, version_id: Option<&str>) -> Option<&'a StoredVersion> {
    let versions = state.buckets.get(bucket)?.objects.get(key)?;
    match version_id {
        Some(wanted) => versions.iter().find(|version| version.version_id == wanted || (wanted == "null" && version.version_id.is_empty())),
        None => versions.first(),
    }
}

/// The bytes a read returns before its range applies: the whole object, or the part the part number names.
fn selected_data(request: &Request, version: &StoredVersion) -> Result<Vec<u8>, Reply> {
    let Some(number) = request.query_value("partNumber").and_then(|number| number.parse::<usize>().ok()) else {
        return Ok(version.data());
    };
    version.parts.get(number.wrapping_sub(1)).cloned().ok_or_else(|| Reply::error(416, "InvalidPart", "the part does not exist"))
}

/// The reply of a successful read of the version, without its body.
fn version_reply(version: &StoredVersion, etag: &str) -> Reply {
    let mut reply = Reply::new(200)
        .header("ETag", &format!("\"{etag}\""))
        .header("Content-Type", &version.content_type)
        .header("Last-Modified", &http_date(version.modified_unix));
    if !version.version_id.is_empty() {
        reply = reply.header("x-amz-version-id", &version.version_id);
    }
    for (name, value) in &version.headers {
        reply = reply.header(name, value);
    }
    if !version.tags.is_empty() {
        reply = reply.header("x-amz-tagging-count", &version.tags.split('&').count().to_string());
    }
    reply
}

/// Applies the range of the request to the data: the partial reply and its body, or the refusal of an unsatisfiable range.
fn ranged(request: &Request, mut reply: Reply, data: Vec<u8>) -> Result<(Reply, Vec<u8>), Reply> {
    let Some(range) = request.header("range") else {
        return Ok((reply, data));
    };
    let Some((start, end)) = parse_range(range, data.len()) else {
        return Err(Reply::error(416, "InvalidRange", "The requested range is not satisfiable"));
    };
    reply.status = 206;
    reply = reply.header("Content-Range", &format!("bytes {start}-{end}/{}", data.len()));
    Ok((reply, data[start..=end].to_vec()))
}

fn get_object(state: &State, request: &Request, bucket: &str, key: &str) -> Reply {
    let head = request.method == "HEAD";
    let missing = || if head { Reply::new(404) } else { Reply::error(404, "NoSuchKey", "The specified key does not exist.") };
    let Some(version) = find_version(state, bucket, key, request.query_value("versionId")) else {
        return missing();
    };
    if version.delete_marker {
        if request.has_query("versionId") {
            return Reply::error(405, "MethodNotAllowed", "The specified method is not allowed against this resource.").header("x-amz-delete-marker", "true");
        }
        return missing().header("x-amz-delete-marker", "true");
    }
    let etag = version.etag();
    if let Some(wanted) = request.header("if-match")
        && wanted.trim_matches('"') != etag
    {
        return Reply::error(412, "PreconditionFailed", "At least one of the pre-conditions you specified did not hold");
    }
    let data = match selected_data(request, version) {
        Ok(data) => data,
        Err(refusal) => return refusal,
    };
    let (mut reply, body) = match ranged(request, version_reply(version, &etag), data) {
        Ok(done) => done,
        Err(refusal) => return refusal,
    };
    if head {
        reply.announce = Some(body.len());
        return reply;
    }
    reply.body(body)
}

fn get_tagging(state: &State, request: &Request, bucket: &str, key: &str) -> Reply {
    let Some(version) = find_version(state, bucket, key, request.query_value("versionId")) else {
        return Reply::error(404, "NoSuchKey", "The specified key does not exist.");
    };
    let mut document = String::from("<Tagging xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><TagSet>");
    for pair in version.tags.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        document.push_str(&format!("<Tag><Key>{}</Key><Value>{}</Value></Tag>", percent_decode(name), percent_decode(value)));
    }
    document.push_str("</TagSet></Tagging>");
    Reply::xml(200, &document)
}

fn delete_object(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    let versioned = state.buckets[bucket].versioned;
    state.next_id += 1;
    let marker_id = format!("version-{}", state.next_id);
    let found = state.buckets.get_mut(bucket).expect("bucket");
    match request.query_value("versionId") {
        Some(version_id) if request.header("x-minio-source-deletemarker") == Some("true") => {
            let marker = StoredVersion { version_id: version_id.to_string(), delete_marker: true, modified_unix: 1_700_000_000, ..Default::default() };
            store_version(found, key, marker);
            Reply::new(204).header("x-amz-delete-marker", "true").header("x-amz-version-id", version_id)
        }
        Some(version_id) => {
            if let Some(versions) = found.objects.get_mut(key) {
                versions.retain(|version| version.version_id != version_id);
                if versions.is_empty() {
                    found.objects.remove(key);
                }
            }
            Reply::new(204)
        }
        None if versioned => {
            let marker = StoredVersion { version_id: marker_id.clone(), delete_marker: true, modified_unix: 1_700_000_000, ..Default::default() };
            store_version(found, key, marker);
            Reply::new(204).header("x-amz-delete-marker", "true").header("x-amz-version-id", &marker_id)
        }
        None => {
            found.objects.remove(key);
            Reply::new(204)
        }
    }
}

/// The keys of the bucket a listing of the prefix shows: objects, and the common prefixes the delimiter folds the rest into.
fn listed_entries<'a>(found: &'a Bucket, prefix: &str, delimiter: &str) -> Vec<(String, Option<&'a StoredVersion>)> {
    let mut entries: Vec<(String, Option<&StoredVersion>)> = Vec::new();
    for (key, versions) in &found.objects {
        let Some(latest) = versions.first() else { continue };
        if !key.starts_with(prefix) || latest.delete_marker {
            continue;
        }
        if !delimiter.is_empty()
            && let Some(position) = key[prefix.len()..].find(delimiter)
        {
            let common = key[..prefix.len() + position + delimiter.len()].to_string();
            if entries.last().is_none_or(|(last, _)| *last != common) {
                entries.push((common, None));
            }
            continue;
        }
        entries.push((key.clone(), Some(latest)));
    }
    entries
}

fn list_objects(state: &State, request: &Request, bucket: &str) -> Reply {
    let with_metadata = request.query_value("metadata") == Some("true");
    let prefix = request.query_value("prefix").unwrap_or("");
    let delimiter = request.query_value("delimiter").unwrap_or("");
    let after = request.query_value("continuation-token").unwrap_or("");
    let found = &state.buckets[bucket];
    let mut entries = listed_entries(found, prefix, delimiter);
    entries.retain(|(key, _)| after.is_empty() || key.as_str() > after);
    let truncated = entries.len() > state.page_size;
    entries.truncate(state.page_size);
    let mut document = String::from("<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>bucket</Name><EncodingType>url</EncodingType>");
    document.push_str(&format!("<IsTruncated>{truncated}</IsTruncated>"));
    if truncated && let Some((last, _)) = entries.last() {
        document.push_str(&format!("<NextContinuationToken>{last}</NextContinuationToken>"));
    }
    for (key, version) in &entries {
        match version {
            Some(version) => document.push_str(&entry_xml("Contents", key, version, (false, with_metadata))),
            None => document.push_str(&format!("<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>", percent_encode(key))),
        }
    }
    document.push_str("</ListBucketResult>");
    Reply::xml(200, &document)
}

/// Every version of every key with the prefix; the flag tells the latest version of its key.
fn version_entries<'a>(found: &'a Bucket, prefix: &str) -> Vec<(&'a String, &'a StoredVersion, bool)> {
    let mut entries: Vec<(&String, &StoredVersion, bool)> = Vec::new();
    for (key, versions) in &found.objects {
        if !key.starts_with(prefix) {
            continue;
        }
        for (index, version) in versions.iter().enumerate() {
            entries.push((key, version, index == 0));
        }
    }
    entries
}

fn list_versions(state: &State, request: &Request, bucket: &str) -> Reply {
    let with_metadata = request.query_value("metadata") == Some("true");
    let prefix = request.query_value("prefix").unwrap_or("");
    let key_marker = request.query_value("key-marker").unwrap_or("");
    let version_marker = request.query_value("version-id-marker").unwrap_or("");
    let found = &state.buckets[bucket];
    let mut entries = version_entries(found, prefix);
    if !key_marker.is_empty() {
        let resume = entries.iter().position(|(key, version, _)| key.as_str() == key_marker && version.version_id == version_marker).map_or(0, |position| position + 1);
        entries.drain(..resume);
    }
    let truncated = entries.len() > state.page_size;
    entries.truncate(state.page_size);
    let mut document = String::from("<ListVersionsResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>bucket</Name><EncodingType>url</EncodingType>");
    document.push_str(&format!("<IsTruncated>{truncated}</IsTruncated>"));
    if truncated && let Some((key, version, _)) = entries.last() {
        document.push_str(&format!("<NextKeyMarker>{}</NextKeyMarker><NextVersionIdMarker>{}</NextVersionIdMarker>", percent_encode(key), version.version_id));
    }
    for (key, version, is_latest) in &entries {
        let tag = if version.delete_marker { "DeleteMarker" } else { "Version" };
        document.push_str(&entry_xml(tag, key, version, (*is_latest, with_metadata)));
    }
    document.push_str("</ListVersionsResult>");
    Reply::xml(200, &document)
}

/// An entry of a listing; `listing` is whether it is the latest version and whether the user metadata is asked for.
fn entry_xml(tag: &str, key: &str, version: &StoredVersion, listing: (bool, bool)) -> String {
    let (is_latest, with_metadata) = listing;
    let user_metadata = if with_metadata && !version.delete_marker {
        let mut document = String::from("<UserMetadata>");
        for (name, value) in version.headers.iter().chain(std::iter::once(&("content-type".to_string(), version.content_type.clone()))) {
            let canonical: Vec<String> = name.split('-').map(|word| word[..1].to_ascii_uppercase() + &word[1..]).collect();
            document.push_str(&format!("<{0}>{1}</{0}>", canonical.join("-"), value));
        }
        document.push_str("</UserMetadata>");
        document
    } else {
        String::new()
    };
    format!(
        "<{tag}><Key>{key}</Key><LastModified>{modified}</LastModified><ETag>&quot;{etag}&quot;</ETag><Size>{size}</Size><StorageClass>STANDARD</StorageClass><VersionId>{version_id}</VersionId><IsLatest>{is_latest}</IsLatest>{user_metadata}</{tag}>",
        key = percent_encode(key),
        modified = iso_date(version.modified_unix),
        etag = version.etag(),
        size = version.data().len(),
        version_id = version.version_id,
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// helpers

/// The payload of a PUT: an aws-chunked body is decoded.
fn payload(request: &Request) -> Vec<u8> {
    let chunked = request.header("content-encoding").is_some_and(|value| value.contains("aws-chunked")) || request.header("x-amz-decoded-content-length").is_some();
    if chunked { decode_chunked(&request.body) } else { request.body.clone() }
}

fn decode_chunked(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < body.len() {
        let Some(line_end) = body[index..].windows(2).position(|window| window == b"\r\n").map(|position| index + position) else { break };
        let head = String::from_utf8_lossy(&body[index..line_end]).to_string();
        let size = usize::from_str_radix(head.split(';').next().unwrap_or("0"), 16).unwrap_or(0);
        index = line_end + 2;
        if size == 0 || index + size > body.len() {
            break;
        }
        out.extend_from_slice(&body[index..index + size]);
        index += size + 2;
    }
    out
}

fn parse_range(header: &str, length: usize) -> Option<(usize, usize)> {
    let spec = header.strip_prefix("bytes=")?;
    let (from, to) = spec.split_once('-')?;
    if from.is_empty() {
        let count: usize = to.parse().ok()?;
        return Some((length.saturating_sub(count), length.saturating_sub(1)));
    }
    let start: usize = from.parse().ok()?;
    let end = if to.is_empty() { length.saturating_sub(1) } else { to.parse::<usize>().ok()?.min(length.saturating_sub(1)) };
    (start < length).then_some((start, end))
}

fn xml_values(text: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else { break };
        found.push(after[..end].to_string());
        rest = &after[end + close.len()..];
    }
    found
}

/// A 32 digit hex fingerprint of the bytes (two FNV-1a rounds): the stand-in of an MD5 ETag.
fn fingerprint(data: &[u8]) -> String {
    let (mut high, mut low) = (0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4_u64);
    for byte in data {
        high = (high ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        low = (low ^ u64::from(*byte).rotate_left(7)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{high:016x}{low:016x}")
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(value) = u8::from_str_radix(&text[index + 1..index + 3], 16)
        {
            out.push(value);
            index += 3;
            continue;
        }
        out.push(if bytes[index] == b'+' { b' ' } else { bytes[index] });
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The civil date of a day count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 { month_part + 3 } else { month_part - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

fn iso_date(unix_seconds: i64) -> String {
    let (year, month, day) = civil_from_days(unix_seconds.div_euclid(86_400));
    let seconds = unix_seconds.rem_euclid(86_400);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z", seconds / 3600, seconds % 3600 / 60, seconds % 60)
}

fn http_date(unix_seconds: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = unix_seconds.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let seconds = unix_seconds.rem_euclid(86_400);
    format!("{}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT", DAYS[days.rem_euclid(7) as usize], MONTHS[(month - 1) as usize], seconds / 3600, seconds % 3600 / 60, seconds % 60)
}
