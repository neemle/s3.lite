//! A remote S3 endpoint for the replication tests: one versioned bucket in memory behind the scripted HTTP server, with
//! objects and versions, delete markers, multipart uploads, tagging, the health endpoint, and failures injected per call.
use md5::{Digest, Md5};
use parking_lot::Mutex;
use s3lite_testkit::scripted_http::{Fake, Req, Resp};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// One version of a key of the remote bucket.
#[derive(Clone, Default)]
pub struct RemoteVersion {
    pub version_id: String,
    pub data: Vec<u8>,
    /// The `x-amz-meta-*` and other stored headers, lower-cased.
    pub headers: Vec<(String, String)>,
    pub tags: Vec<(String, String)>,
    pub delete_marker: bool,
}

impl RemoteVersion {
    pub fn etag(&self) -> String {
        hex::encode(Md5::digest(&self.data))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

/// A failure the endpoint answers in place of every call of `method` whose path contains the text.
struct Injected {
    method: &'static str,
    path_contains: &'static str,
    /// A query parameter the request must carry, or empty for any request.
    query: &'static str,
    status: u16,
    code: &'static str,
}

struct Upload {
    key: String,
    parts: BTreeMap<u32, Vec<u8>>,
    headers: Vec<(String, String)>,
}

pub struct RemoteState {
    pub bucket: String,
    pub bucket_exists: bool,
    pub versioning_enabled: bool,
    pub health_status: u16,
    pub versions: BTreeMap<String, Vec<RemoteVersion>>,
    uploads: HashMap<String, Upload>,
    next_id: u64,
    injected: Vec<Injected>,
}

pub struct RemoteS3 {
    pub fake: Fake,
    pub state: Arc<Mutex<RemoteState>>,
}

impl RemoteS3 {
    /// A versioned bucket with the given name.
    pub async fn start(bucket: &str) -> RemoteS3 {
        let state = Arc::new(Mutex::new(RemoteState { bucket: bucket.to_string(), bucket_exists: true, versioning_enabled: true, health_status: 200, versions: BTreeMap::new(), uploads: HashMap::new(), next_id: 0, injected: Vec::new() }));
        let handler_state = state.clone();
        let fake = Fake::start(move |request| handle(&handler_state, request)).await;
        RemoteS3 { fake, state }
    }

    /// `host:port` as the endpoint of a bucket target.
    pub fn endpoint(&self) -> String {
        self.fake.host()
    }

    /// The versions of a key, oldest first.
    pub fn versions(&self, key: &str) -> Vec<RemoteVersion> {
        self.state.lock().versions.get(key).cloned().unwrap_or_default()
    }

    /// The newest version of a key that is not a delete marker.
    pub fn latest(&self, key: &str) -> Option<RemoteVersion> {
        self.versions(key).into_iter().rev().find(|version| !version.delete_marker)
    }

    /// Stores a version as if a replication of another site had written it.
    pub fn store(&self, key: &str, data: &[u8], headers: &[(&str, &str)]) -> String {
        let mut state = self.state.lock();
        let version_id = next_version_id(&mut state);
        let headers = headers.iter().map(|(name, value)| (name.to_ascii_lowercase(), (*value).to_string())).collect();
        state.versions.entry(key.to_string()).or_default().push(RemoteVersion { version_id: version_id.clone(), data: data.to_vec(), headers, ..Default::default() });
        version_id
    }

    /// Every later call of the method whose path contains the text is answered with the error.
    pub fn fail_always(&self, method: &'static str, path_contains: &'static str, status: u16, code: &'static str) {
        self.state.lock().injected.push(Injected { method, path_contains, query: "", status, code });
    }

    /// The same for the calls that carry the query parameter (the part uploads and the completion of an upload have `uploadId`);
    /// the failure is the status and the code of the answer.
    #[allow(dead_code)]
    pub fn fail_always_with_query(&self, method: &'static str, path_contains: &'static str, query: &'static str, (status, code): (u16, &'static str)) {
        self.state.lock().injected.push(Injected { method, path_contains, query, status, code });
    }

    pub fn clear_failures(&self) {
        self.state.lock().injected.clear();
    }
}

fn next_version_id(state: &mut RemoteState) -> String {
    state.next_id += 1;
    format!("00000000-0000-4000-8000-{:012}", state.next_id)
}

fn decoded_body(request: &Req) -> Vec<u8> {
    if !request.header("content-encoding").is_some_and(|encoding| encoding.contains("aws-chunked")) {
        return request.body.clone();
    }
    // the body is a sequence of `<hex size>[;extensions]\r\n<data>\r\n` chunks that ends with a chunk of size zero
    let (body, mut decoded, mut index) = (&request.body, Vec::new(), 0);
    while index < body.len() {
        let Some(line_end) = body[index..].windows(2).position(|window| window == b"\r\n").map(|position| index + position) else { break };
        let head = String::from_utf8_lossy(&body[index..line_end]).to_string();
        let size = usize::from_str_radix(head.split(';').next().unwrap_or("0"), 16).unwrap_or(0);
        index = line_end + 2;
        if size == 0 || index + size > body.len() {
            break;
        }
        decoded.extend_from_slice(&body[index..index + size]);
        index += size + 2;
    }
    decoded
}

fn stored_headers(request: &Req) -> Vec<(String, String)> {
    request.headers.iter().filter(|(name, _)| name.starts_with("x-amz-meta-") || name.starts_with("x-minio-") || matches!(name.as_str(), "content-type" | "x-amz-storage-class" | "x-amz-tagging" | "x-amz-object-lock-mode" | "x-amz-object-lock-retain-until-date" | "x-amz-object-lock-legal-hold")).cloned().collect()
}

fn percent_decoded(text: &str) -> String {
    percent_encoding::percent_decode_str(text).decode_utf8_lossy().to_string()
}

fn handle(state: &Arc<Mutex<RemoteState>>, request: &Req) -> Resp {
    let mut state = state.lock();
    if let Some(failure) = take_injected(&mut state, request) {
        return failure;
    }
    let path = request.path.trim_start_matches('/');
    if path.ends_with("health/live") {
        return Resp::new(state.health_status);
    }
    let (bucket, key) = path.split_once('/').map_or((path.to_string(), String::new()), |(bucket, key)| (bucket.to_string(), percent_decoded(key)));
    if bucket != state.bucket || !state.bucket_exists {
        return error(404, "NoSuchBucket", "the bucket does not exist");
    }
    if key.is_empty() {
        return bucket_call(&state, request);
    }
    object_call(&mut state, request, &key)
}

fn take_injected(state: &mut RemoteState, request: &Req) -> Option<Resp> {
    let injected = state.injected.iter().find(|injected| injected.method == request.method && request.path.contains(injected.path_contains) && (injected.query.is_empty() || request.has_query(injected.query)))?;
    Some(error(injected.status, injected.code, "injected failure"))
}

fn error(status: u16, code: &str, message: &str) -> Resp {
    if status == 0 {
        return Resp::hang_up();
    }
    Resp::error(status, code, message)
}

fn bucket_call(state: &RemoteState, request: &Req) -> Resp {
    match (request.method.as_str(), request.has_query("versioning")) {
        ("HEAD", _) => Resp::ok(),
        ("GET", true) => {
            let status = if state.versioning_enabled { "<Status>Enabled</Status>" } else { "" };
            Resp::xml(200, &format!("<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{status}</VersioningConfiguration>"))
        }
        _ => error(405, "MethodNotAllowed", "not served by the remote"),
    }
}

fn not_served() -> Resp {
    error(405, "MethodNotAllowed", "not served by the remote")
}

fn object_call(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    match request.method.as_str() {
        "POST" => post_object_call(state, request, key),
        "PUT" => put_object_call(state, request, key),
        "GET" if request.has_query("tagging") => get_tagging(state, request, key),
        "GET" | "HEAD" => read_object(state, request, key),
        "DELETE" => delete_object_call(state, request, key),
        _ => not_served(),
    }
}

fn post_object_call(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    if request.has_query("uploads") {
        return start_upload(state, request, key);
    }
    if request.has_query("uploadId") {
        return complete_upload(state, request, key);
    }
    not_served()
}

fn put_object_call(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    if request.has_query("uploadId") {
        return put_part(state, request);
    }
    if request.has_query("tagging") {
        return put_tagging(state, request, key);
    }
    if request.has_query("retention") || request.has_query("legal-hold") {
        return Resp::ok();
    }
    if request.header("x-amz-copy-source").is_some() {
        return copy_over_itself(state, request, key);
    }
    put_object(state, request, key)
}

fn delete_object_call(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    if request.has_query("uploadId") {
        state.uploads.remove(request.query_value("uploadId").unwrap_or_default());
        return Resp::new(204);
    }
    if request.has_query("tagging") {
        return set_tags(state, request, key, Vec::new());
    }
    delete_object(state, request, key)
}

fn put_object(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    let version_id = next_version_id(state);
    let version = RemoteVersion { version_id: version_id.clone(), data: decoded_body(request), headers: stored_headers(request), ..Default::default() };
    let etag = version.etag();
    state.versions.entry(key.to_string()).or_default().push(version);
    Resp::ok().header("ETag", &format!("\"{etag}\"")).header("x-amz-version-id", &version_id)
}

fn find_version<'a>(state: &'a mut RemoteState, request: &Req, key: &str) -> Option<&'a mut RemoteVersion> {
    let versions = state.versions.get_mut(key)?;
    match request.query_value("versionId") {
        Some(version_id) => versions.iter_mut().find(|version| version.version_id == version_id),
        None => versions.last_mut(),
    }
}

/// The `(first, last)` byte range of a `Range: bytes=first-[last]` header.
fn requested_range(request: &Req) -> Option<(usize, Option<usize>)> {
    request.header("range").and_then(|value| value.strip_prefix("bytes=")).and_then(|value| value.split_once('-')).map(|(start, end)| (start.parse::<usize>().unwrap_or(0), end.parse::<usize>().ok()))
}

/// The body of the answer and the response that starts it (a full or a partial one).
fn ranged_response(version: &RemoteVersion, range: Option<(usize, Option<usize>)>) -> (Vec<u8>, Resp) {
    let total = version.data.len();
    match range {
        Some((first, last)) => {
            let last = last.map_or(total - 1, |last| last.min(total - 1));
            (version.data[first..=last].to_vec(), Resp::new(206).header("Content-Range", &format!("bytes {first}-{last}/{total}")))
        }
        None => (version.data.clone(), Resp::ok()),
    }
}

fn with_object_headers(response: Resp, version: &RemoteVersion, length: usize) -> Resp {
    let mut response = response.header("ETag", &format!("\"{}\"", version.etag())).header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT").header("x-amz-version-id", &version.version_id).header("Content-Length", &length.to_string());
    for (name, value) in &version.headers {
        response = response.header(name, value);
    }
    if !version.tags.is_empty() {
        response = response.header("x-amz-tagging-count", &version.tags.len().to_string());
    }
    response
}

fn read_object(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    let head = request.method == "HEAD";
    let missing = || if head { Resp::new(404) } else { error(404, "NoSuchKey", "the key does not exist") };
    let Some(version) = find_version(state, request, key).map(|version| version.clone()) else {
        return if request.has_query("versionId") && head { Resp::new(404).header("x-amz-version-id", request.query_value("versionId").unwrap_or_default()) } else { missing() };
    };
    if version.delete_marker {
        return Resp::new(if request.has_query("versionId") { 405 } else { 404 }).header("x-amz-delete-marker", "true").header("x-amz-version-id", &version.version_id);
    }
    let range = requested_range(request);
    if let Some((first, _)) = range
        && first >= version.data.len()
    {
        return if head { Resp::new(416) } else { error(416, "InvalidRange", "the requested range is not satisfiable") };
    }
    let (body, response) = ranged_response(&version, range);
    let response = with_object_headers(response, &version, body.len());
    if head {
        return response;
    }
    response.body(&body)
}

fn delete_object(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    if let Some(version_id) = request.query_value("versionId") {
        if request.header("x-minio-source-deletemarker") == Some("true") {
            // a replicated delete marker keeps the version ID it has at the source
            state.versions.entry(key.to_string()).or_default().push(RemoteVersion { version_id: version_id.to_string(), delete_marker: true, ..Default::default() });
            return Resp::new(204).header("x-amz-delete-marker", "true").header("x-amz-version-id", version_id);
        }
        let versions = state.versions.entry(key.to_string()).or_default();
        let before = versions.len();
        versions.retain(|version| version.version_id != version_id);
        if versions.len() == before {
            return error(404, "NoSuchVersion", "the version does not exist");
        }
        return Resp::new(204).header("x-amz-version-id", version_id);
    }
    let version_id = next_version_id(state);
    state.versions.entry(key.to_string()).or_default().push(RemoteVersion { version_id: version_id.clone(), delete_marker: true, ..Default::default() });
    Resp::new(204).header("x-amz-delete-marker", "true").header("x-amz-version-id", &version_id)
}

fn copy_over_itself(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    let Some(version) = find_version(state, request, key) else {
        return error(404, "NoSuchKey", "the source does not exist");
    };
    if request.header("x-amz-metadata-directive") == Some("REPLACE") {
        version.headers = stored_headers(request);
    }
    let (version_id, etag) = (version.version_id.clone(), version.etag());
    Resp::xml(200, &format!("<CopyObjectResult><ETag>&quot;{etag}&quot;</ETag><LastModified>2024-01-02T03:04:05.000Z</LastModified></CopyObjectResult>")).header("x-amz-version-id", &version_id)
}

fn tags_of(request: &Req) -> Vec<(String, String)> {
    let body = request.body_str();
    let mut tags = Vec::new();
    for tag in body.split("<Tag>").skip(1) {
        let text = |name: &str| tag.split(&format!("<{name}>")).nth(1).and_then(|rest| rest.split(&format!("</{name}>")).next()).unwrap_or_default().to_string();
        tags.push((text("Key"), text("Value")));
    }
    tags
}

fn put_tagging(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    set_tags(state, request, key, tags_of(request))
}

fn set_tags(state: &mut RemoteState, request: &Req, key: &str, tags: Vec<(String, String)>) -> Resp {
    match find_version(state, request, key) {
        Some(version) => {
            version.tags = tags;
            Resp::new(if request.method == "DELETE" { 204 } else { 200 })
        }
        None => error(404, "NoSuchKey", "the key does not exist"),
    }
}

fn get_tagging(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    let Some(version) = find_version(state, request, key) else {
        return error(404, "NoSuchKey", "the key does not exist");
    };
    let tags: String = version.tags.iter().map(|(name, value)| format!("<Tag><Key>{name}</Key><Value>{value}</Value></Tag>")).collect();
    Resp::xml(200, &format!("<Tagging><TagSet>{tags}</TagSet></Tagging>"))
}

fn start_upload(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    state.next_id += 1;
    let upload_id = format!("upload-{}", state.next_id);
    state.uploads.insert(upload_id.clone(), Upload { key: key.to_string(), parts: BTreeMap::new(), headers: stored_headers(request) });
    Resp::xml(200, &format!("<InitiateMultipartUploadResult><Bucket>{}</Bucket><Key>{key}</Key><UploadId>{upload_id}</UploadId></InitiateMultipartUploadResult>", state.bucket))
}

fn put_part(state: &mut RemoteState, request: &Req) -> Resp {
    let part_number: u32 = request.query_value("partNumber").and_then(|number| number.parse().ok()).unwrap_or(0);
    let data = decoded_body(request);
    let etag = hex::encode(Md5::digest(&data));
    match state.uploads.get_mut(request.query_value("uploadId").unwrap_or_default()) {
        Some(upload) => {
            upload.parts.insert(part_number, data);
            Resp::ok().header("ETag", &format!("\"{etag}\""))
        }
        None => error(404, "NoSuchUpload", "no such upload"),
    }
}

fn complete_upload(state: &mut RemoteState, request: &Req, key: &str) -> Resp {
    let Some(upload) = state.uploads.remove(request.query_value("uploadId").unwrap_or_default()) else {
        return error(404, "NoSuchUpload", "no such upload");
    };
    let body = request.body_str();
    let mut data = Vec::new();
    let mut part_count = 0;
    for number in body.split("<PartNumber>").skip(1).filter_map(|part| part.split("</PartNumber>").next()).filter_map(|number| number.parse::<u32>().ok()) {
        let Some(part) = upload.parts.get(&number) else {
            return error(400, "InvalidPart", "a part is missing");
        };
        data.extend_from_slice(part);
        part_count += 1;
    }
    let version_id = next_version_id(state);
    let version = RemoteVersion { version_id: version_id.clone(), data, headers: upload.headers, ..Default::default() };
    let etag = format!("{}-{part_count}", version.etag());
    state.versions.entry(upload.key).or_default().push(version);
    Resp::xml(200, &format!("<CompleteMultipartUploadResult><Bucket>{}</Bucket><Key>{key}</Key><ETag>&quot;{etag}&quot;</ETag></CompleteMultipartUploadResult>", state.bucket)).header("x-amz-version-id", &version_id)
}
