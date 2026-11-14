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

fn payload(req: &Req) -> Vec<u8> {
    let chunked = req.header("content-encoding").map(|v| v.contains("aws-chunked")).unwrap_or(false);
    if chunked {
        decode_chunked(&req.body)
    } else {
        req.body.clone()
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

fn xml_tag(s: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{}>", tag), format!("</{}>", tag));
    let mut out = Vec::new();
    let mut rest = s;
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
        let fake = Fake::start(move |req| handle(&st, req)).await;
        MemS3 { fake, state }
    }

    /// The same store behind a TLS listener.
    pub async fn start_tls() -> MemS3 {
        let state = Arc::new(Mutex::new(State { page_size: 1000, ..Default::default() }));
        let st = state.clone();
        let fake = Fake::start_tls(move |req| handle(&st, req)).await;
        MemS3 { fake, state }
    }

    pub fn put(&self, bucket_key: &str, data: &[u8]) {
        self.state.lock().unwrap().objects.insert(bucket_key.to_string(), Stored { data: data.to_vec(), content_type: "application/octet-stream".into(), meta: vec![] });
    }

    pub fn get(&self, bucket_key: &str) -> Option<Vec<u8>> {
        self.state.lock().unwrap().objects.get(bucket_key).map(|s| s.data.clone())
    }
}

fn handle(st: &Arc<Mutex<State>>, req: &Req) -> Resp {
    let mut s = st.lock().unwrap();
    let path = req.path.trim_start_matches('/');
    let (bucket, key) = match path.split_once('/') {
        Some((b, k)) => (b.to_string(), pct(k)),
        None => (path.to_string(), String::new()),
    };
    let full = format!("{}/{}", bucket, key);
    if key.is_empty() {
        return bucket_level(&mut s, req, &bucket);
    }
    match req.method.as_str() {
        "POST" if req.has_query("uploads") => {
            s.next_upload += 1;
            let id = format!("upload-{}", s.next_upload);
            let content_type = req.header("content-type").unwrap_or("").to_string();
            s.uploads.insert(id.clone(), Upload { key: full, parts: Default::default(), content_type });
            Resp::xml(200, &format!("<InitiateMultipartUploadResult><Bucket>{}</Bucket><Key>{}</Key><UploadId>{}</UploadId></InitiateMultipartUploadResult>", bucket, key, id))
        }
        "POST" if req.has_query("uploadId") => {
            let id = req.q("uploadId").unwrap().to_string();
            let body = req.body_str();
            let order: Vec<u32> = xml_tag(&body, "PartNumber").iter().map(|n| n.parse().unwrap()).collect();
            let up = match s.uploads.remove(&id) {
                Some(u) => u,
                None => return Resp::error(404, "NoSuchUpload", "no such upload"),
            };
            let mut data = Vec::new();
            for n in &order {
                match up.parts.get(n) {
                    Some(p) => data.extend_from_slice(p),
                    None => return Resp::error(400, "InvalidPart", "missing part"),
                }
            }
            let etag = format!("{}-{}", md5_hex(&data), order.len());
            s.objects.insert(up.key.clone(), Stored { data, content_type: up.content_type, meta: vec![] });
            Resp::xml(200, &format!("<CompleteMultipartUploadResult><Location>http://x/{}</Location><Bucket>{}</Bucket><Key>{}</Key><ETag>&quot;{}&quot;</ETag></CompleteMultipartUploadResult>", full, bucket, key, etag)).header("x-amz-version-id", "v-complete")
        }
        "DELETE" if req.has_query("uploadId") => {
            let id = req.q("uploadId").unwrap().to_string();
            s.uploads.remove(&id);
            s.aborted.push(id);
            Resp::new(204)
        }
        "GET" if req.has_query("uploadId") => {
            let id = req.q("uploadId").unwrap();
            let up = match s.uploads.get(id) {
                Some(u) => u,
                None => return Resp::error(404, "NoSuchUpload", "no such upload"),
            };
            let mut x = String::from("<ListPartsResult><IsTruncated>false</IsTruncated>");
            for (n, p) in &up.parts {
                x.push_str(&format!("<Part><PartNumber>{}</PartNumber><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;{}&quot;</ETag><Size>{}</Size></Part>", n, md5_hex(p), p.len()));
            }
            x.push_str("</ListPartsResult>");
            Resp::xml(200, &x)
        }
        "PUT" if req.has_query("uploadId") && req.has_query("partNumber") => {
            let n: u32 = req.q("partNumber").unwrap().parse().unwrap();
            if s.fail_part == Some(n) {
                return Resp::error(400, "InvalidPart", "injected failure");
            }
            let id = req.q("uploadId").unwrap().to_string();
            let data = payload(req);
            let etag = md5_hex(&data);
            match s.uploads.get_mut(&id) {
                Some(u) => {
                    u.parts.insert(n, data);
                    Resp::ok().header("ETag", &format!("\"{}\"", etag))
                }
                None => Resp::error(404, "NoSuchUpload", "no such upload"),
            }
        }
        "PUT" if req.header("x-amz-copy-source").is_some() => {
            let src = pct(req.header("x-amz-copy-source").unwrap().trim_start_matches('/'));
            let src = src.split('?').next().unwrap().to_string();
            match s.objects.get(&src).cloned() {
                Some(o) => {
                    let etag = md5_hex(&o.data);
                    s.objects.insert(full, o);
                    Resp::xml(200, &format!("<CopyObjectResult><ETag>&quot;{}&quot;</ETag><LastModified>2024-01-02T03:04:05.000Z</LastModified></CopyObjectResult>", etag)).header("x-amz-version-id", "v-copy")
                }
                None => Resp::error(404, "NoSuchKey", "source missing"),
            }
        }
        "PUT" if req.has_query("tagging") || req.has_query("retention") || req.has_query("legal-hold") => Resp::ok(),
        "PUT" => {
            let data = payload(req);
            let etag = md5_hex(&data);
            let meta = req.headers.iter().filter(|(k, _)| k.starts_with("x-amz-meta-")).cloned().collect();
            let content_type = req.header("content-type").unwrap_or("").to_string();
            s.objects.insert(full, Stored { data, content_type, meta });
            Resp::ok().header("ETag", &format!("\"{}\"", etag))
        }
        "GET" | "HEAD" => {
            let o = match s.objects.get(&full) {
                Some(o) => o.clone(),
                None => return if req.method == "HEAD" { Resp::new(404) } else { Resp::error(404, "NoSuchKey", "The specified key does not exist.") },
            };
            let mut r = Resp::ok().header("ETag", &format!("\"{}\"", md5_hex(&o.data))).header("Content-Type", &o.content_type).header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT");
            for (k, v) in &o.meta {
                r = r.header(k, v);
            }
            let body = match req.header("range").and_then(|h| parse_range(h, o.data.len())) {
                Some((a, b)) => {
                    r.status = 206;
                    r = r.header("Content-Range", &format!("bytes {}-{}/{}", a, b, o.data.len()));
                    o.data[a..=b].to_vec()
                }
                None if req.header("range").is_some() => return Resp::error(416, "InvalidRange", "range not satisfiable"),
                None => o.data.clone(),
            };
            if req.method == "HEAD" {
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

fn pct(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string()
}

fn bucket_level(s: &mut State, req: &Req, bucket: &str) -> Resp {
    match req.method.as_str() {
        "PUT" | "HEAD" => Resp::ok(),
        "DELETE" => Resp::new(204),
        "POST" if req.has_query("delete") => {
            let body = req.body_str();
            let mut errors = String::new();
            for k in xml_tag(&body, "Key") {
                if k.starts_with("fail-") {
                    errors.push_str(&format!("<Error><Key>{}</Key><Code>AccessDenied</Code><Message>denied</Message></Error>", k));
                } else {
                    s.objects.remove(&format!("{}/{}", bucket, k));
                }
            }
            Resp::xml(200, &format!("<DeleteResult>{}</DeleteResult>", errors))
        }
        "GET" if req.has_query("list-type") || req.has_query("prefix") || req.has_query("delimiter") || req.has_query("versions") => list(s, req, bucket),
        _ => Resp::error(405, "MethodNotAllowed", "unsupported in the fake"),
    }
}

fn list(s: &State, req: &Req, bucket: &str) -> Resp {
    let prefix = req.q("prefix").unwrap_or("");
    let delimiter = req.q("delimiter").unwrap_or("");
    let after = req.q("continuation-token").or(req.q("start-after")).or(req.q("marker")).unwrap_or("").to_string();
    let max = req.q("max-keys").and_then(|m| m.parse().ok()).unwrap_or(s.page_size).min(s.page_size);
    let bprefix = format!("{}/", bucket);
    let mut entries: Vec<(String, Option<&Stored>)> = Vec::new();
    for (full, o) in s.objects.range(format!("{}{}", bprefix, prefix)..) {
        let key = match full.strip_prefix(&bprefix) {
            Some(k) => k,
            None => break,
        };
        if !key.starts_with(prefix) {
            break;
        }
        if delimiter != "" {
            if let Some(i) = key[prefix.len()..].find(delimiter) {
                let cp = format!("{}{}", prefix, &key[prefix.len()..prefix.len() + i + delimiter.len()]);
                if entries.last().map(|(k, o)| o.is_none() && *k == cp).unwrap_or(false) {
                    continue;
                }
                entries.push((cp, None));
                continue;
            }
        }
        entries.push((key.to_string(), Some(o)));
    }
    entries.retain(|(k, _)| k.as_str() > after.as_str());
    let truncated = entries.len() > max;
    entries.truncate(max);
    let versions = req.has_query("versions");
    let mut x = String::from("<ListBucketResult><Name>b</Name><EncodingType>url</EncodingType>");
    x.push_str(&format!("<IsTruncated>{}</IsTruncated>", truncated));
    if truncated {
        let last = &entries.last().unwrap().0;
        if req.has_query("versions") {
            x.push_str(&format!("<NextKeyMarker>{}</NextKeyMarker><NextVersionIdMarker>v</NextVersionIdMarker>", last));
        } else if req.has_query("list-type") {
            x.push_str(&format!("<NextContinuationToken>{}</NextContinuationToken>", last));
        } else {
            x.push_str(&format!("<NextMarker>{}</NextMarker>", last));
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
            None => x.push_str(&format!("<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>", k)),
        }
    }
    x.push_str("</ListBucketResult>");
    Resp::xml(200, &x)
}
