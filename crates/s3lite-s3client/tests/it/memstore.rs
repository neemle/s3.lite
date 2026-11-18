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
            Some(p) => i + p,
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
    let chunked = request.header("content-encoding").is_some_and(|v| v.contains("aws-chunked"));
    if chunked {
        decode_chunked(&request.body)
    } else {
        request.body.clone()
    }
}

fn parse_range(h: &str, len: usize) -> Option<(usize, usize)> {
    let spec = h.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() {
        let n: usize = b.parse().ok()?;
        return Some((len.saturating_sub(n), len.saturating_sub(1)));
    }
    let start: usize = a.parse().ok()?;
    let end: usize = if b.is_empty() { len.saturating_sub(1) } else { b.parse::<usize>().ok()?.min(len.saturating_sub(1)) };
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
        self.state.lock().unwrap().objects.get(bucket_key).map(|s| s.data.clone())
    }
}

fn handle(st: &Arc<Mutex<State>>, request: &Req) -> Resp {
    let mut s = st.lock().unwrap();
    let path = request.path.trim_start_matches('/');
    let (bucket, key) = match path.split_once('/') {
        Some((b, k)) => (b.to_string(), pct(k)),
        None => (path.to_string(), String::new()),
    };
    let full = format!("{bucket}/{key}");
    if key.is_empty() {
        return bucket_level(&mut s, request, &bucket);
    }
    match request.method.as_str() {
        "POST" if request.has_query("uploads") => {
            s.next_upload += 1;
            let id = format!("upload-{}", s.next_upload);
            let content_type = request.header("content-type").unwrap_or("").to_string();
            s.uploads.insert(id.clone(), Upload { key: full, parts: Default::default(), content_type });
            Resp::xml(200, &format!("<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{key}</Key><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"))
        }
        "POST" if request.has_query("uploadId") => {
            let id = request.q("uploadId").unwrap().to_string();
            let body = request.body_str();
            let order: Vec<u32> = xml_tag(&body, "PartNumber").iter().map(|n| n.parse().unwrap()).collect();
            let Some(up) = s.uploads.remove(&id) else { return Resp::error(404, "NoSuchUpload", "no such upload") };
            let mut data = Vec::new();
            for n in &order {
                match up.parts.get(n) {
                    Some(p) => data.extend_from_slice(p),
                    None => return Resp::error(400, "InvalidPart", "missing part"),
                }
            }
            let etag = format!("{}-{}", md5_hex(&data), order.len());
            s.objects.insert(up.key.clone(), Stored { data, content_type: up.content_type, meta: vec![] });
            Resp::xml(200, &format!("<CompleteMultipartUploadResult><Location>http://x/{full}</Location><Bucket>{bucket}</Bucket><Key>{key}</Key><ETag>&quot;{etag}&quot;</ETag></CompleteMultipartUploadResult>")).header("x-amz-version-id", "v-complete")
        }
        "DELETE" if request.has_query("uploadId") => {
            let id = request.q("uploadId").unwrap().to_string();
            s.uploads.remove(&id);
            s.aborted.push(id);
            Resp::new(204)
        }
        "GET" if request.has_query("uploadId") => {
            let id = request.q("uploadId").unwrap();
            let Some(up) = s.uploads.get(id) else { return Resp::error(404, "NoSuchUpload", "no such upload") };
            let mut x = String::from("<ListPartsResult><IsTruncated>false</IsTruncated>");
            for (n, p) in &up.parts {
                x.push_str(&format!("<Part><PartNumber>{}</PartNumber><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;{}&quot;</ETag><Size>{}</Size></Part>", n, md5_hex(p), p.len()));
            }
            x.push_str("</ListPartsResult>");
            Resp::xml(200, &x)
        }
        "PUT" if request.has_query("uploadId") && request.has_query("partNumber") => {
            let n: u32 = request.q("partNumber").unwrap().parse().unwrap();
            if s.fail_part == Some(n) {
                return Resp::error(400, "InvalidPart", "injected failure");
            }
            let id = request.q("uploadId").unwrap().to_string();
            let data = payload(request);
            let etag = md5_hex(&data);
            match s.uploads.get_mut(&id) {
                Some(u) => {
                    u.parts.insert(n, data);
                    Resp::ok().header("ETag", &format!("\"{etag}\""))
                }
                None => Resp::error(404, "NoSuchUpload", "no such upload"),
            }
        }
        "PUT" if request.header("x-amz-copy-source").is_some() => {
            let source = pct(request.header("x-amz-copy-source").unwrap().trim_start_matches('/'));
            let source = source.split('?').next().unwrap().to_string();
            match s.objects.get(&source).cloned() {
                Some(o) => {
                    let etag = md5_hex(&o.data);
                    s.objects.insert(full, o);
                    Resp::xml(200, &format!("<CopyObjectResult><ETag>&quot;{etag}&quot;</ETag><LastModified>2024-01-02T03:04:05.000Z</LastModified></CopyObjectResult>")).header("x-amz-version-id", "v-copy")
                }
                None => Resp::error(404, "NoSuchKey", "source missing"),
            }
        }
        "PUT" if request.has_query("tagging") || request.has_query("retention") || request.has_query("legal-hold") => Resp::ok(),
        "PUT" => {
            let data = payload(request);
            let etag = md5_hex(&data);
            let metadata = request.headers.iter().filter(|(k, _)| k.starts_with("x-amz-meta-")).cloned().collect();
            let content_type = request.header("content-type").unwrap_or("").to_string();
            s.objects.insert(full, Stored { data, content_type, meta: metadata });
            Resp::ok().header("ETag", &format!("\"{etag}\""))
        }
        "GET" | "HEAD" => {
            let o = match s.objects.get(&full) {
                Some(o) => o.clone(),
                None => return if request.method == "HEAD" { Resp::new(404) } else { Resp::error(404, "NoSuchKey", "The specified key does not exist.") },
            };
            let mut r = Resp::ok().header("ETag", &format!("\"{}\"", md5_hex(&o.data))).header("Content-Type", &o.content_type).header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT");
            for (k, v) in &o.meta {
                r = r.header(k, v);
            }
            let body = match request.header("range").and_then(|h| parse_range(h, o.data.len())) {
                Some((a, b)) => {
                    r.status = 206;
                    r = r.header("Content-Range", &format!("bytes {}-{}/{}", a, b, o.data.len()));
                    o.data[a..=b].to_vec()
                }
                None if request.header("range").is_some() => return Resp::error(416, "InvalidRange", "range not satisfiable"),
                None => o.data,
            };
            if request.method == "HEAD" {
                r = r.header("Content-Length", &body.len().to_string());
                r.body = Vec::new();
                r
            } else {
                r.body(&body)
            }
        }
        "DELETE" => {
            s.objects.remove(&full);
            Resp::new(204)
        }
        _ => Resp::error(405, "MethodNotAllowed", "unsupported in the fake"),
    }
}

fn pct(text: &str) -> String {
    percent_encoding::percent_decode_str(text).decode_utf8_lossy().to_string()
}

fn bucket_level(s: &mut State, request: &Req, bucket: &str) -> Resp {
    match request.method.as_str() {
        "PUT" | "HEAD" => Resp::ok(),
        "DELETE" => Resp::new(204),
        "POST" if request.has_query("delete") => {
            let body = request.body_str();
            let mut errors = String::new();
            for k in xml_tag(&body, "Key") {
                if k.starts_with("fail-") {
                    errors.push_str(&format!("<Error><Key>{k}</Key><Code>AccessDenied</Code><Message>denied</Message></Error>"));
                } else {
                    s.objects.remove(&format!("{bucket}/{k}"));
                }
            }
            Resp::xml(200, &format!("<DeleteResult>{errors}</DeleteResult>"))
        }
        "GET" if request.has_query("list-type") || request.has_query("prefix") || request.has_query("delimiter") || request.has_query("versions") => list(s, request, bucket),
        _ => Resp::error(405, "MethodNotAllowed", "unsupported in the fake"),
    }
}

fn list(s: &State, request: &Req, bucket: &str) -> Resp {
    let prefix = request.q("prefix").unwrap_or("");
    let delimiter = request.q("delimiter").unwrap_or("");
    let after = request.q("continuation-token").or(request.q("start-after")).or(request.q("marker")).unwrap_or("").to_string();
    let max = request.q("max-keys").and_then(|m| m.parse().ok()).unwrap_or(s.page_size).min(s.page_size);
    let bprefix = format!("{bucket}/");
    let mut entries: Vec<(String, Option<&Stored>)> = Vec::new();
    for (full, o) in s.objects.range(format!("{}{}", bprefix, prefix)..) {
        let Some(key) = full.strip_prefix(&bprefix) else { break };
        if !key.starts_with(prefix) {
            break;
        }
        if delimiter != ""
            && let Some(i) = key[prefix.len()..].find(delimiter) {
                let cp = format!("{}{}", prefix, &key[prefix.len()..prefix.len() + i + delimiter.len()]);
                if entries.last().is_some_and(|(k, o)| o.is_none() && *k == cp) {
                    continue;
                }
                entries.push((cp, None));
                continue;
            }
        entries.push((key.to_string(), Some(o)));
    }
    entries.retain(|(k, _)| k.as_str() > after.as_str());
    let truncated = entries.len() > max;
    entries.truncate(max);
    let versions = request.has_query("versions");
    let mut x = String::from("<ListBucketResult><Name>b</Name><EncodingType>url</EncodingType>");
    x.push_str(&format!("<IsTruncated>{truncated}</IsTruncated>"));
    if truncated {
        let last = &entries.last().unwrap().0;
        if request.has_query("versions") {
            x.push_str(&format!("<NextKeyMarker>{last}</NextKeyMarker><NextVersionIdMarker>v</NextVersionIdMarker>"));
        } else if request.has_query("list-type") {
            x.push_str(&format!("<NextContinuationToken>{last}</NextContinuationToken>"));
        } else {
            x.push_str(&format!("<NextMarker>{last}</NextMarker>"));
        }
    }
    for (k, o) in &entries {
        match o {
            Some(o) => {
                let tag = if versions { "Version" } else { "Contents" };
                x.push_str(&format!(
                    "<{t}><Key>{k}</Key><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;{e}&quot;</ETag><Size>{n}</Size><StorageClass>STANDARD</StorageClass><VersionId>v1</VersionId><IsLatest>true</IsLatest></{t}>",
                    t = tag,
                    k = k,
                    e = md5_hex(&o.data),
                    n = o.data.len()
                ));
            }
            None => x.push_str(&format!("<CommonPrefixes><Prefix>{k}</Prefix></CommonPrefixes>")),
        }
    }
    x.push_str("</ListBucketResult>");
    Resp::xml(200, &x)
}
