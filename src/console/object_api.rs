//! Object endpoints: list, download, upload, metadata, delete (single and multiple).
use super::authz;
use super::backend::{BackendError, DeleteReq, ListReq, ObjectEntry, ObjectMeta, PutReq, MAX_UPLOAD_BYTES};
use super::http::{self, Resp};
use super::iam_port::{Access, Identity};
use super::multipart;
use super::router::{Call, ConsoleApp};
use serde_json::{json, Value};

const DEFAULT_LIST_LIMIT: usize = 1000;
const MAX_LIST_LIMIT: usize = 100_000;
const DELETE_MANY_LIMIT: usize = 4 << 20;
const FILENAME_SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'.')
    .remove(b'-')
    .remove(b'_');

/// object_json is the console `bucketObject` model; zero values are omitted like Go `omitempty`, and the version
/// fields only appear in a versions listing.
pub fn object_json(e: &ObjectEntry, versions: bool) -> Value {
    let prefix = e.name.ends_with('/') && e.last_modified.is_empty();
    let modified = if prefix { "0001-01-01T00:00:00Z" } else { e.last_modified.as_str() };
    let mut v = super::go_api::compact(json!({
        "name": e.name,
        "last_modified": modified,
        "is_latest": versions && e.is_latest,
        "is_delete_marker": e.is_delete_marker,
        "version_id": if versions { e.version_id.clone() } else { String::new() },
        "etag": e.etag,
    }));
    v["size"] = json!(e.size);
    v
}

fn failed(e: BackendError) -> Resp {
    http::api_error(&e)
}

pub fn list_request(bucket: &str, call: &Call) -> ListReq {
    let limit = call.q("limit").parse::<usize>().unwrap_or(DEFAULT_LIST_LIMIT);
    ListReq {
        bucket: bucket.to_string(),
        prefix: call.q("prefix"),
        recursive: http::query_bool(&call.query, "recursive"),
        versions: http::query_bool(&call.query, "with_versions"),
        limit: limit.clamp(1, MAX_LIST_LIMIT),
    }
}

/// list answers `GET /buckets/{bucket_name}/objects`.
pub async fn list(app: &ConsoleApp, bucket: &str, call: &Call) -> Resp {
    match app.backend.list_objects(&list_request(bucket, call)).await {
        Ok(v) => {
            let with_versions = http::query_bool(&call.query, "with_versions");
            let (files, dirs): (Vec<&ObjectEntry>, Vec<&ObjectEntry>) = v.iter().partition(|o| !o.name.ends_with('/'));
            let items: Vec<Value> = files.into_iter().chain(dirs).map(|o| object_json(o, with_versions)).collect();
            http::json(200, &super::go_api::compact(json!({ "objects": super::go_api::arr(items.clone()), "total": items.len() })))
        }
        Err(e) => failed(e),
    }
}

fn disposition(name: &str, inline: bool) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    let ascii: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded = percent_encoding::utf8_percent_encode(base, FILENAME_SET);
    let kind = if inline { "inline" } else { "attachment" };
    if ascii == base {
        return format!("{}; filename=\"{}\"", kind, ascii);
    }
    format!("{}; filename=\"{}\"; filename*=UTF-8''{}", kind, ascii, encoded)
}

pub fn stream_body(rx: super::backend::BodyStream) -> http::Body {
    use futures::StreamExt;
    use http_body_util::{BodyExt, StreamBody};
    let stream = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
    StreamBody::new(stream.map(|r| r.map(hyper::body::Frame::data))).boxed_unsync()
}

/// stat_failure is the plain-text 404 of a download whose object cannot be read.
fn stat_failure(key: &str, version: &str, e: BackendError) -> Resp {
    let text = format!("failed to get Stat() response from server for {} (version {}): {}\n", key, version, e.message);
    http::text(if e.status == 404 { 404 } else { 500 }, &text)
}

/// download answers `GET /buckets/{bucket_name}/objects/download`.
pub async fn download(app: &ConsoleApp, bucket: &str, call: &Call) -> Resp {
    let key = call.q("prefix");
    if key.is_empty() || key.ends_with('/') {
        return failed(BackendError::bad_request(
            "an object key is required, folders cannot be downloaded",
        ));
    }
    let version = call.q("version_id");
    let data = match app.backend.get_object(bucket, &key, &version).await {
        Ok(d) => d,
        Err(e) => return stat_failure(&key, &version, e),
    };
    let preview = http::query_bool(&call.query, "preview");
    let name = match call.q("override_file_name") {
        n if !n.is_empty() => n,
        _ => key.clone(),
    };
    let ctype = if !data.entry.content_type.is_empty() {
        data.entry.content_type.clone()
    } else {
        "application/octet-stream".to_string()
    };
    let mut resp = http::with_body(200, &ctype, stream_body(data.body));
    http::set_header(&mut resp, "Content-Disposition", &disposition(&name, preview));
    http::set_header(&mut resp, "Content-Length", &data.entry.size.to_string());
    resp
}

fn meta_json(m: &ObjectMeta) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("Content-Type".into(), json!(m.entry.content_type));
    map.insert("ETag".into(), json!(m.entry.etag));
    map.insert("Last-Modified".into(), json!(m.entry.last_modified));
    map.insert("Content-Length".into(), json!(m.entry.size));
    for (k, v) in &m.user_defined {
        map.insert(k.clone(), json!(v));
    }
    json!({ "objectMetadata": Value::Object(map) })
}

/// metadata answers `GET /buckets/{bucket_name}/objects/metadata`.
pub async fn metadata(app: &ConsoleApp, bucket: &str, call: &Call) -> Resp {
    let version = match call.q("versionID") {
        v if !v.is_empty() => v,
        _ => call.q("version_id"),
    };
    match app.backend.object_info(bucket, &call.q("prefix"), &version).await {
        Ok(m) => http::json(200, &meta_json(&m)),
        Err(e) => failed(e),
    }
}

fn upload_key(prefix: &str, filename: &str) -> Result<String, BackendError> {
    let key = if prefix.is_empty() || prefix.ends_with('/') {
        format!("{}{}", prefix, filename)
    } else {
        prefix.to_string()
    };
    if key.is_empty() || key.ends_with('/') {
        return Err(BackendError::bad_request("an object key is required"));
    }
    Ok(key)
}

async fn put_request(bucket: &str, call: &mut Call) -> Result<PutReq, BackendError> {
    let ctype = call
        .headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let boundary =
        multipart::boundary(&ctype).ok_or_else(|| BackendError::bad_request("expected a multipart/form-data body"))?;
    let body = call.read_body(MAX_UPLOAD_BYTES).await?;
    let part = multipart::first_part(&body, &boundary)?;
    Ok(PutReq {
        bucket: bucket.to_string(),
        key: upload_key(&call.q("prefix"), &part.filename)?,
        content_type: part.content_type,
        data: part.data,
    })
}

/// upload answers `POST /buckets/{bucket_name}/objects/upload?prefix=<key>` (multipart/form-data).
pub async fn upload(app: &ConsoleApp, bucket: &str, call: &mut Call) -> Resp {
    let req = match put_request(bucket, call).await {
        Ok(r) => r,
        Err(e) => return failed(e),
    };
    match app.backend.put_object(req).await {
        Ok(()) => http::empty(200),
        Err(e) => failed(e),
    }
}

/// delete answers `DELETE /buckets/{bucket_name}/objects?prefix=&version_id=&recursive=`.
pub async fn delete(app: &ConsoleApp, bucket: &str, call: &Call) -> Resp {
    let req = DeleteReq {
        bucket: bucket.to_string(),
        key: call.q("prefix"),
        version_id: call.q("version_id"),
        recursive: http::query_bool(&call.query, "recursive"),
    };
    if req.key.is_empty() {
        return failed(BackendError::bad_request("prefix is required"));
    }
    match app.backend.delete_object(&req).await {
        Ok(()) => http::empty(200),
        Err(e) => failed(e),
    }
}

fn delete_requests(bucket: &str, body: &[u8]) -> Result<Vec<DeleteReq>, BackendError> {
    let files: Vec<Value> =
        serde_json::from_slice(body).map_err(|_| BackendError::bad_request("invalid delete request"))?;
    let text = |f: &Value, k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Ok(files
        .iter()
        .map(|f| DeleteReq {
            bucket: bucket.to_string(),
            key: text(f, "path"),
            version_id: text(f, "versionID"),
            recursive: f.get("recursive").and_then(Value::as_bool).unwrap_or(false),
        })
        .filter(|r| !r.key.is_empty())
        .collect())
}

/// delete_many answers `POST /buckets/{bucket_name}/delete-objects`.
pub async fn delete_many(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> Resp {
    let raw = match call.read_body(DELETE_MANY_LIMIT).await {
        Ok(b) => b,
        Err(e) => return failed(e),
    };
    let reqs = match delete_requests(bucket, &raw) {
        Ok(r) => r,
        Err(e) => return failed(e),
    };
    for r in &reqs {
        if let Err(e) = authz::require(app, who, &Access::s3("s3:DeleteObject", bucket, &r.key)).await {
            return failed(e);
        }
    }
    for r in &reqs {
        if let Err(e) = app.backend.delete_object(r).await {
            return failed(e);
        }
    }
    http::empty(200)
}
