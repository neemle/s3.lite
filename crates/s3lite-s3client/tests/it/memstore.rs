//! A small in-memory S3 behind the scripted endpoint: objects, ranges, multipart uploads, listing,
//! multi-delete and server side copy. Enough to run the client end to end.
#![allow(dead_code)]
use crate::fake::{Fake, Req, Resp};
use md5::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct State {
    /// "bucket/key" -> (data, content type, extra response headers)
    pub objects: BTreeMap<String, Stored>,
    pub uploads: BTreeMap<String, Upload>,
    pub next_upload: u32,
    /// Fail the n-th part upload (1-based) with a 500 that is not retried by the client.
    pub fail_part: Option<u32>,
    pub aborted: Vec<String>,
    pub page_size: usize,
}

#[derive(Clone, Default)]
pub struct Stored {
    pub data: Vec<u8>,
    pub content_type: String,
    pub meta: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Upload {
    pub key: String,
    pub parts: BTreeMap<u32, Vec<u8>>,
    pub content_type: String,
}

pub struct MemS3 {
    pub fake: Fake,
    pub state: Arc<Mutex<State>>,
}

pub fn md5_hex(data: &[u8]) -> String {
    hex::encode(md5::Md5::digest(data))
}

/// Decodes an aws-chunked body into the payload (signatures are not checked here).
pub fn decode_chunked(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let line_end = match body[i..].windows(2).position(|w| w == b"\r\n") {
            Some(offset) => i + offset,
            None => break,
        };
        let head = String::from_utf8_lossy(&body[i..line_end]).to_string();
        let size = usize::from_str_radix(head.split(';').next().unwrap(), 16).unwrap_or(0);
        i = line_end + 2;
        if size == 0 {
            break;
        }
        out.extend_from_slice(&body[i..i + size]);
        i += size + 2;
    }
    out
}

fn payload(request: &Req) -> Vec<u8> {
    let chunked = request.header("content-encoding").is_some_and(|header| header.contains("aws-chunked"));
    if chunked {
        decode_chunked(&request.body)
    } else {
        request.body.clone()
    }
}

fn parse_range(range_header: &str, len: usize) -> Option<(usize, usize)> {
    let spec = range_header.strip_prefix("bytes=")?;
    let (first, end_text) = spec.split_once('-')?;
    if first.is_empty() {
        let n: usize = end_text.parse().ok()?;
        return Some((len.saturating_sub(n), len.saturating_sub(1)));
    }
    let start: usize = first.parse().ok()?;
    let end: usize = if end_text.is_empty() { len.saturating_sub(1) } else { end_text.parse::<usize>().ok()?.min(len.saturating_sub(1)) };
    if start >= len {
        return None;
    }
    Some((start, end))
}

fn xml_tag(text: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        match after.find(&close) {
            Some(j) => {
                out.push(after[..j].to_string());
                rest = &after[j + close.len()..];
            }
            None => break,
        }
    }
    out
}

impl MemS3 {
    pub async fn start() -> MemS3 {
        let state = Arc::new(Mutex::new(State { page_size: 1000, ..Default::default() }));
        let st = state.clone();
        let fake = Fake::start(move |request| handle(&st, request)).await;
        MemS3 { fake, state }
    }

    /// The same store behind a TLS listener.
    pub async fn start_tls() -> MemS3 {
        let state = Arc::new(Mutex::new(State { page_size: 1000, ..Default::default() }));
        let st = state.clone();
        let fake = crate::fake::start_tls(move |request| handle(&st, request)).await;
        MemS3 { fake, state }
    }

    pub fn put(&self, bucket_key: &str, data: &[u8]) {
        self.state.lock().unwrap().objects.insert(bucket_key.to_string(), Stored { data: data.to_vec(), content_type: "application/octet-stream".into(), meta: vec![] });
    }

    pub fn get(&self, bucket_key: &str) -> Option<Vec<u8>> {
        self.state.lock().unwrap().objects.get(bucket_key).map(|stored| stored.data.clone())
    }
}

/// The bucket, key and "bucket/key" of an object level request.
struct ObjectTarget {
    bucket: String,
    key: String,
    full: String,
}

fn handle(st: &Arc<Mutex<State>>, request: &Req) -> Resp {
    let mut guard = st.lock().unwrap();
    let path = request.path.trim_start_matches('/');
    let (bucket, key) = match path.split_once('/') {
        Some((bucket_part, k)) => (bucket_part.to_string(), pct(k)),
        None => (path.to_string(), String::new()),
    };
    let full = format!("{bucket}/{key}");
    if key.is_empty() {
        return bucket_level(&mut guard, request, &bucket);
    }
    object_level(&mut guard, request, &ObjectTarget { bucket, key, full })
}

fn method_not_allowed() -> Resp {
    Resp::error(405, "MethodNotAllowed", "unsupported in the fake")
}

fn object_level(state: &mut State, request: &Req, target: &ObjectTarget) -> Resp {
    match request.method.as_str() {
        "POST" => object_post(state, request, target),
        "PUT" => object_put(state, request, target),
        "GET" if request.has_query("uploadId") => list_parts(state, request),
        "GET" | "HEAD" => get_object(state, request, &target.full),
        "DELETE" => object_delete(state, request, &target.full),
        _ => method_not_allowed(),
    }
}

fn object_post(state: &mut State, request: &Req, target: &ObjectTarget) -> Resp {
    if request.has_query("uploads") {
        initiate_upload(state, request, target)
    } else if request.has_query("uploadId") {
        complete_upload(state, request, target)
    } else {
        method_not_allowed()
    }
}

fn is_subresource_put(request: &Req) -> bool {
    request.has_query("tagging") || request.has_query("retention") || request.has_query("legal-hold")
}

fn object_put(state: &mut State, request: &Req, target: &ObjectTarget) -> Resp {
    if request.has_query("uploadId") && request.has_query("partNumber") {
        upload_part(state, request)
    } else if request.header("x-amz-copy-source").is_some() {
        copy_object(state, request, &target.full)
    } else if is_subresource_put(request) {
        Resp::ok()
    } else {
        put_object(state, request, &target.full)
    }
}

fn object_delete(state: &mut State, request: &Req, full: &str) -> Resp {
    if request.has_query("uploadId") {
        let id = request.q("uploadId").unwrap().to_string();
        state.uploads.remove(&id);
        state.aborted.push(id);
        return Resp::new(204);
    }
    state.objects.remove(full);
    Resp::new(204)
}

fn initiate_upload(state: &mut State, request: &Req, target: &ObjectTarget) -> Resp {
    state.next_upload += 1;
    let id = format!("upload-{}", state.next_upload);
    let content_type = request.header("content-type").unwrap_or("").to_string();
    state.uploads.insert(id.clone(), Upload { key: target.full.clone(), parts: Default::default(), content_type });
    let (bucket, key) = (&target.bucket, &target.key);
    Resp::xml(200, &format!("<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{key}</Key><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"))
}

/// The concatenated data of the parts in the order given, `None` when a part is missing.
fn assemble_parts(upload: &Upload, order: &[u32]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    for n in order {
        data.extend_from_slice(upload.parts.get(n)?);
    }
    Some(data)
}

fn complete_upload(state: &mut State, request: &Req, target: &ObjectTarget) -> Resp {
    let id = request.q("uploadId").unwrap().to_string();
    let body = request.body_str();
    let order: Vec<u32> = xml_tag(&body, "PartNumber").iter().map(|n| n.parse().unwrap()).collect();
    let Some(up) = state.uploads.remove(&id) else { return Resp::error(404, "NoSuchUpload", "no such upload") };
    let Some(data) = assemble_parts(&up, &order) else { return Resp::error(400, "InvalidPart", "missing part") };
    let etag = format!("{}-{}", md5_hex(&data), order.len());
    state.objects.insert(up.key.clone(), Stored { data, content_type: up.content_type, meta: vec![] });
    let (bucket, key, full) = (&target.bucket, &target.key, &target.full);
    Resp::xml(200, &format!("<CompleteMultipartUploadResult><Location>http://x/{full}</Location><Bucket>{bucket}</Bucket><Key>{key}</Key><ETag>&quot;{etag}&quot;</ETag></CompleteMultipartUploadResult>")).header("x-amz-version-id", "v-complete")
}

fn list_parts(state: &State, request: &Req) -> Resp {
    let id = request.q("uploadId").unwrap();
    let Some(up) = state.uploads.get(id) else { return Resp::error(404, "NoSuchUpload", "no such upload") };
    let mut x = String::from("<ListPartsResult><IsTruncated>false</IsTruncated>");
    for (n, part_data) in &up.parts {
        x.push_str(&format!("<Part><PartNumber>{}</PartNumber><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;{}&quot;</ETag><Size>{}</Size></Part>", n, md5_hex(part_data), part_data.len()));
    }
    x.push_str("</ListPartsResult>");
    Resp::xml(200, &x)
}

fn upload_part(state: &mut State, request: &Req) -> Resp {
    let n: u32 = request.q("partNumber").unwrap().parse().unwrap();
    if state.fail_part == Some(n) {
        return Resp::error(400, "InvalidPart", "injected failure");
    }
    let id = request.q("uploadId").unwrap().to_string();
    let data = payload(request);
    let etag = md5_hex(&data);
    match state.uploads.get_mut(&id) {
        Some(upload) => {
            upload.parts.insert(n, data);
            Resp::ok().header("ETag", &format!("\"{etag}\""))
        }
        None => Resp::error(404, "NoSuchUpload", "no such upload"),
    }
}

fn copy_object(state: &mut State, request: &Req, full: &str) -> Resp {
    let source = pct(request.header("x-amz-copy-source").unwrap().trim_start_matches('/'));
    let source = source.split('?').next().unwrap().to_string();
    match state.objects.get(&source).cloned() {
        Some(stored) => {
            let etag = md5_hex(&stored.data);
            state.objects.insert(full.to_string(), stored);
            Resp::xml(200, &format!("<CopyObjectResult><ETag>&quot;{etag}&quot;</ETag><LastModified>2024-01-02T03:04:05.000Z</LastModified></CopyObjectResult>")).header("x-amz-version-id", "v-copy")
        }
        None => Resp::error(404, "NoSuchKey", "source missing"),
    }
}

fn put_object(state: &mut State, request: &Req, full: &str) -> Resp {
    let data = payload(request);
    let etag = md5_hex(&data);
    let metadata = request.headers.iter().filter(|(k, _)| k.starts_with("x-amz-meta-")).cloned().collect();
    let content_type = request.header("content-type").unwrap_or("").to_string();
    state.objects.insert(full.to_string(), Stored { data, content_type, meta: metadata });
    Resp::ok().header("ETag", &format!("\"{etag}\""))
}

fn get_object(state: &State, request: &Req, full: &str) -> Resp {
    let Some(stored) = state.objects.get(full).cloned() else {
        return if request.method == "HEAD" { Resp::new(404) } else { Resp::error(404, "NoSuchKey", "The specified key does not exist.") };
    };
    let resp = object_response(&stored);
    let (resp, body) = match apply_range(request, resp, stored) {
        Ok(parts) => parts,
        Err(rejection) => return rejection,
    };
    if request.method == "HEAD" {
        head_response(resp, &body)
    } else {
        resp.body(&body)
    }
}

fn object_response(stored: &Stored) -> Resp {
    let mut resp = Resp::ok().header("ETag", &format!("\"{}\"", md5_hex(&stored.data))).header("Content-Type", &stored.content_type).header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT");
    for (k, meta_value) in &stored.meta {
        resp = resp.header(k, meta_value);
    }
    resp
}

/// The status and body for the `Range` header of the request; the error is the 416 answer.
fn apply_range(request: &Req, mut resp: Resp, stored: Stored) -> Result<(Resp, Vec<u8>), Resp> {
    match request.header("range").and_then(|header| parse_range(header, stored.data.len())) {
        Some((range_start, bucket_part)) => {
            resp.status = 206;
            resp = resp.header("Content-Range", &format!("bytes {}-{}/{}", range_start, bucket_part, stored.data.len()));
            Ok((resp, stored.data[range_start..=bucket_part].to_vec()))
        }
        None if request.header("range").is_some() => Err(Resp::error(416, "InvalidRange", "range not satisfiable")),
        None => Ok((resp, stored.data)),
    }
}

fn head_response(mut resp: Resp, body: &[u8]) -> Resp {
    resp = resp.header("Content-Length", &body.len().to_string());
    resp.body = Vec::new();
    resp
}

fn pct(text: &str) -> String {
    percent_encoding::percent_decode_str(text).decode_utf8_lossy().to_string()
}

fn is_list_request(request: &Req) -> bool {
    request.has_query("list-type") || request.has_query("prefix") || request.has_query("delimiter") || request.has_query("versions")
}

fn delete_objects(state: &mut State, request: &Req, bucket: &str) -> Resp {
    let body = request.body_str();
    let mut errors = String::new();
    for k in xml_tag(&body, "Key") {
        if k.starts_with("fail-") {
            errors.push_str(&format!("<Error><Key>{k}</Key><Code>AccessDenied</Code><Message>denied</Message></Error>"));
        } else {
            state.objects.remove(&format!("{bucket}/{k}"));
        }
    }
    Resp::xml(200, &format!("<DeleteResult>{errors}</DeleteResult>"))
}

fn bucket_level(state: &mut State, request: &Req, bucket: &str) -> Resp {
    match request.method.as_str() {
        "PUT" | "HEAD" => Resp::ok(),
        "DELETE" => Resp::new(204),
        "POST" if request.has_query("delete") => delete_objects(state, request, bucket),
        "GET" if is_list_request(request) => list(state, request, bucket),
        _ => method_not_allowed(),
    }
}

/// The common prefix a key rolls up into for the delimiter, if it has one after the prefix.
fn delimiter_prefix(key: &str, prefix: &str, delimiter: &str) -> Option<String> {
    if delimiter.is_empty() {
        return None;
    }
    let i = key[prefix.len()..].find(delimiter)?;
    Some(format!("{}{}", prefix, &key[prefix.len()..prefix.len() + i + delimiter.len()]))
}

fn push_common_prefix(entries: &mut Vec<(String, Option<&Stored>)>, common_prefix: String) {
    if entries.last().is_some_and(|(k, stored)| stored.is_none() && *k == common_prefix) {
        return;
    }
    entries.push((common_prefix, None));
}

fn collect_entries<'a>(state: &'a State, bprefix: &str, prefix: &str, delimiter: &str) -> Vec<(String, Option<&'a Stored>)> {
    let mut entries: Vec<(String, Option<&Stored>)> = Vec::new();
    for (full, stored) in state.objects.range(format!("{}{}", bprefix, prefix)..) {
        let Some(key) = full.strip_prefix(bprefix) else { break };
        if !key.starts_with(prefix) {
            break;
        }
        match delimiter_prefix(key, prefix, delimiter) {
            Some(common_prefix) => push_common_prefix(&mut entries, common_prefix),
            None => entries.push((key.to_string(), Some(stored))),
        }
    }
    entries
}

fn append_next_marker(x: &mut String, request: &Req, last: &str) {
    if request.has_query("versions") {
        x.push_str(&format!("<NextKeyMarker>{last}</NextKeyMarker><NextVersionIdMarker>v</NextVersionIdMarker>"));
    } else if request.has_query("list-type") {
        x.push_str(&format!("<NextContinuationToken>{last}</NextContinuationToken>"));
    } else {
        x.push_str(&format!("<NextMarker>{last}</NextMarker>"));
    }
}

fn append_entry(x: &mut String, k: &str, stored: Option<&Stored>, versions: bool) {
    match stored {
        Some(stored) => {
            let tag = if versions { "Version" } else { "Contents" };
            x.push_str(&format!(
                "<{tag}><Key>{k}</Key><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;{etag}&quot;</ETag><Size>{size}</Size><StorageClass>STANDARD</StorageClass><VersionId>v1</VersionId><IsLatest>true</IsLatest></{tag}>",
                etag = md5_hex(&stored.data),
                size = stored.data.len()
            ));
        }
        None => x.push_str(&format!("<CommonPrefixes><Prefix>{k}</Prefix></CommonPrefixes>")),
    }
}

fn list(state: &State, request: &Req, bucket: &str) -> Resp {
    let prefix = request.q("prefix").unwrap_or("");
    let delimiter = request.q("delimiter").unwrap_or("");
    let after = request.q("continuation-token").or(request.q("start-after")).or(request.q("marker")).unwrap_or("").to_string();
    let max = request.q("max-keys").and_then(|raw_max| raw_max.parse().ok()).unwrap_or(state.page_size).min(state.page_size);
    let bprefix = format!("{bucket}/");
    let mut entries = collect_entries(state, &bprefix, prefix, delimiter);
    entries.retain(|(k, _)| k.as_str() > after.as_str());
    let truncated = entries.len() > max;
    entries.truncate(max);
    let versions = request.has_query("versions");
    let mut x = String::from("<ListBucketResult><Name>b</Name><EncodingType>url</EncodingType>");
    x.push_str(&format!("<IsTruncated>{truncated}</IsTruncated>"));
    if truncated {
        append_next_marker(&mut x, request, &entries.last().unwrap().0);
    }
    for (k, stored) in &entries {
        append_entry(&mut x, k, *stored, versions);
    }
    x.push_str("</ListBucketResult>");
    Resp::xml(200, &x)
}
