//! Object operations beyond browse/upload/download: share links, legal hold, retention, tags, restore,
//! multi-object zip download and the public shared-object download.
use super::backend::{BackendError, BackendResult};
use super::bucket_cfg_api::tagging_doc;
use super::go_api::{body_json, coded, text};
use super::http::{self, ApiResult, Resp};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::{failure, require_ok, PresignReq, ServerApi, ServerReq, DEFAULT_MESSAGE};
use super::xml_lite::element;
use super::zip_stream::ZipWriter;
use base64::Engine;
use bytes::Bytes;
use serde_json::{json, Value};

const NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";
const WEEK_SECS: u64 = 7 * 24 * 3600;

fn key_path(bucket: &str, key: &str) -> String {
    format!("{}/{}", bucket, key)
}

/// version_required is the go-swagger error of a missing `version_id` query.
fn version_required(call: &Call) -> Result<String, Resp> {
    match super::go_api::version_id(call) {
        v if v.is_empty() => Err(coded(422, 602, "version_id in query is required")),
        v => Ok(v),
    }
}

/// parse_duration reads a Go duration like `90s`, `1h30m` or `168h` in seconds.
pub fn parse_duration(s: &str) -> Option<u64> {
    let (mut total, mut num) = (0f64, String::new());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        let unit = match c {
            's' => 1.0,
            'm' => 60.0,
            'h' => 3600.0,
            _ => return None,
        };
        total += num.parse::<f64>().ok()? * unit;
        num.clear();
    }
    num.is_empty().then_some(total as u64)
}

fn expiry(call: &Call) -> Result<u64, Resp> {
    let raw = call.q("expires");
    if raw.is_empty() {
        return Ok(WEEK_SECS);
    }
    match parse_duration(&raw) {
        Some(n) if n > 0 && n <= WEEK_SECS => Ok(n),
        _ => Err(http::api_error(&BackendError { status: 500, message: DEFAULT_MESSAGE.into(), detail: "invalid expiry".into() })),
    }
}

fn console_base(call: &Call) -> String {
    let host = call.headers.get("host").and_then(|h| h.to_str().ok()).unwrap_or("localhost");
    let proto = call.headers.get("x-forwarded-proto").and_then(|h| h.to_str().ok()).unwrap_or("http");
    format!("{}://{}", proto, host)
}

/// share answers `GET /buckets/{bucket_name}/objects/share`: a link of this console to the presigned object URL.
pub async fn share(app: &ConsoleApp, who: &Identity, bucket: &str, call: &Call) -> ApiResult {
    let version = match version_required(call) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let secs = match expiry(call) {
        Ok(n) => n,
        Err(r) => return Ok(r),
    };
    let key = call.q("prefix");
    let url = app.server.presign_get(who, &PresignReq { bucket, key: &key, version: &version, expires_secs: secs })?;
    let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url.as_bytes());
    let link = format!("{}/api/v1/download-shared-object/{}", console_base(call), token);
    Ok(http::json(200, &Value::String(link)))
}

async fn put_sub(app: &ConsoleApp, who: &Identity, req: ServerReq) -> ApiResult {
    require_ok(app.server.send(who, req).await?)?;
    Ok(http::empty(200))
}

fn object_req(bucket: &str, call: &Call, sub: &str, version: &str) -> ServerReq {
    ServerReq::s3("PUT", &key_path(bucket, &call.q("prefix"))).q(sub, "").q("versionId", version)
}

/// legal_hold answers `PUT /buckets/{bucket_name}/objects/legalhold`.
pub async fn legal_hold(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let version = match version_required(call) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let status = if text(&v, "status") == "enabled" { "ON" } else { "OFF" };
    let doc = format!("<LegalHold xmlns=\"{}\">{}</LegalHold>", NS, element("Status", status));
    put_sub(app, who, object_req(bucket, call, "legal-hold", &version).body(doc)).await
}

/// retention answers `PUT /buckets/{bucket_name}/objects/retention`.
pub async fn retention(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let version = match version_required(call) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let mode = text(&v, "mode").to_uppercase();
    let doc = format!(
        "<Retention xmlns=\"{}\">{}{}</Retention>",
        NS,
        element("Mode", &mode),
        element("RetainUntilDate", &text(&v, "expires"))
    );
    let mut req = object_req(bucket, call, "retention", &version).body(doc);
    if v.get("governance_bypass").and_then(Value::as_bool).unwrap_or(false) {
        req = req.h("x-amz-bypass-governance-retention", "true");
    }
    put_sub(app, who, req).await
}

/// delete_retention answers `DELETE /buckets/{bucket_name}/objects/retention`.
pub async fn delete_retention(app: &ConsoleApp, who: &Identity, bucket: &str, call: &Call) -> ApiResult {
    let version = match version_required(call) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let doc = format!("<Retention xmlns=\"{}\"></Retention>", NS);
    let req = object_req(bucket, call, "retention", &version).body(doc).h("x-amz-bypass-governance-retention", "true");
    put_sub(app, who, req).await
}

/// tags answers `PUT /buckets/{bucket_name}/objects/tags`.
pub async fn tags(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let version = match version_required(call) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let map = v.get("tags").and_then(Value::as_object).cloned().unwrap_or_default();
    put_sub(app, who, object_req(bucket, call, "tagging", &version).body(tagging_doc(&map))).await
}

/// restore answers `PUT /buckets/{bucket_name}/objects/restore`: the version is copied over the key as the newest.
pub async fn restore(app: &ConsoleApp, who: &Identity, bucket: &str, call: &Call) -> ApiResult {
    let version = match version_required(call) {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let key = call.q("prefix");
    let enc = |s: &str| percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string().replace("%2F", "/");
    let source = format!("/{}/{}?versionId={}", bucket, enc(&key), version);
    let req = ServerReq::s3("PUT", &key_path(bucket, &key)).h("x-amz-copy-source", &source);
    put_sub(app, who, req).await
}

// ---- versions listing ------------------------------------------------------------------------------------

fn put_field(v: &mut Value, k: &str, x: Option<&str>) {
    if let Some(x) = x.filter(|x| !x.is_empty()) {
        v[k] = json!(x);
    }
}

fn lock_fields(v: &mut Value, h: &super::server_port::ServerResp) {
    put_field(v, "retention_mode", h.header("x-amz-object-lock-mode"));
    let until = h.header("x-amz-object-lock-retain-until-date");
    let until = until.map(|d| d.split('.').next().unwrap_or(d).trim_end_matches('Z').to_string() + "Z");
    put_field(v, "retention_until_date", until.as_deref());
    put_field(v, "legal_hold_status", h.header("x-amz-object-lock-legal-hold"));
}

async fn tag_fields(app: &ConsoleApp, who: &Identity, bucket: &str, o: &super::backend::ObjectEntry) -> Option<Value> {
    let mut t = ServerReq::s3("GET", &key_path(bucket, &o.name)).q("tagging", "");
    if !o.version_id.is_empty() {
        t = t.q("versionId", &o.version_id);
    }
    let r = app.server.send(who, t).await.ok()?;
    Some(Value::Object(super::bucket_cfg_api::tags_of(&r.text())))
}

async fn version_details(app: &ConsoleApp, who: &Identity, bucket: &str, o: &super::backend::ObjectEntry) -> Value {
    let mut v = super::object_api::object_json(o, true);
    if o.is_delete_marker || o.name.ends_with('/') {
        return v;
    }
    let mut req = ServerReq::s3("HEAD", &key_path(bucket, &o.name));
    if !o.version_id.is_empty() {
        req = req.q("versionId", &o.version_id);
    }
    let Ok(h) = app.server.send(who, req).await else { return v };
    lock_fields(&mut v, &h);
    if h.header("x-amz-tagging-count").map(|c| c != "0").unwrap_or(false) {
        if let Some(tags) = tag_fields(app, who, bucket, o).await {
            v["tags"] = tags;
        }
    }
    v
}

/// list_versions answers `GET /buckets/{bucket_name}/objects` with `with_versions=true`: every version with its
/// retention, legal hold and tags.
pub async fn list_versions(app: &ConsoleApp, who: &Identity, bucket: &str, call: &Call) -> ApiResult {
    super::authz::require(app, who, &super::iam_port::Access::s3("s3:ListBucket", bucket, &call.q("prefix"))).await?;
    let entries = app.backend.list_objects(&super::object_api::list_request(bucket, call)).await?;
    let (files, dirs): (Vec<_>, Vec<_>) = entries.iter().partition(|o| !o.name.ends_with('/'));
    let mut items = Vec::with_capacity(entries.len());
    for o in files.into_iter().chain(dirs) {
        items.push(version_details(app, who, bucket, o).await);
    }
    let total = items.len();
    super::go_api::ok_json(&super::go_api::compact(json!({ "objects": super::go_api::arr(items), "total": total })))
}

// ---- metadata ---------------------------------------------------------------------------------------------

fn title_case(name: &str) -> String {
    let parts: Vec<String> = name
        .split('-')
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect();
    parts.join("-")
}

/// is_object_header tells whether a response header belongs to the object metadata S3 client reports.
fn is_object_header(name: &str) -> bool {
    let skip = ["x-amz-request-id", "x-amz-id-2", "x-amz-version-id", "x-amz-delete-marker", "x-amz-bucket-region"];
    if skip.contains(&name) {
        return false;
    }
    name.starts_with("x-amz-") || name.starts_with("x-minio-") && !name.starts_with("x-minio-deployment")
        || matches!(name, "content-type" | "content-encoding" | "content-disposition" | "content-language" | "cache-control" | "expires")
}

fn metadata_json(headers: &[(String, String)]) -> Value {
    let mut map = serde_json::Map::new();
    for (k, v) in headers.iter().filter(|(k, _)| is_object_header(k)) {
        let entry = map.entry(title_case(k)).or_insert_with(|| json!([]));
        if let Some(a) = entry.as_array_mut() {
            a.push(json!(v));
        }
    }
    json!({ "objectMetadata": Value::Object(map) })
}

/// metadata answers `GET /buckets/{bucket_name}/objects/metadata`: the object headers as the server reports them.
pub async fn metadata(app: &ConsoleApp, who: &Identity, bucket: &str, call: &Call) -> ApiResult {
    let version = super::go_api::version_id(call);
    let key = call.q("prefix");
    let mut req = ServerReq::s3("HEAD", &key_path(bucket, &key));
    if !version.is_empty() {
        req = req.q("versionId", &version);
    }
    let r = app.server.send(who, req).await?;
    if !r.ok() {
        let detail = match app.backend.object_info(bucket, &key, &version).await {
            Err(e) => e.message,
            Ok(_) => format!("{}", r.status),
        };
        return Err(BackendError { status: 500, message: DEFAULT_MESSAGE.into(), detail });
    }
    super::go_api::ok_json(&metadata_json(&r.headers))
}

// ---- download-multiple -----------------------------------------------------------------------------------

async fn open_all(app: &ConsoleApp, who: &Identity, bucket: &str, keys: &[String]) -> Result<(), Resp> {
    for k in keys {
        let r = app.server.send(who, ServerReq::s3("HEAD", &key_path(bucket, k))).await.map_err(super::go_api::failed)?;
        if r.status == 404 {
            return Err(http::text(404, "Not Found\n"));
        }
        if !r.ok() {
            return Err(super::go_api::failed(failure(&r)));
        }
    }
    Ok(())
}

/// ZipJob streams the objects of one bucket into a zip body on behalf of one identity.
struct ZipJob {
    server: std::sync::Arc<dyn ServerApi>,
    who: Identity,
    bucket: String,
    tx: tokio::sync::mpsc::Sender<std::io::Result<Bytes>>,
}

fn zip_body(job: ZipJob, keys: Vec<String>, rx: tokio::sync::mpsc::Receiver<std::io::Result<Bytes>>) -> http::Body {
    use futures::StreamExt;
    use http_body_util::{BodyExt, StreamBody};
    tokio::spawn(async move {
        let mut zip = ZipWriter::new();
        for k in &keys {
            if job.feed_entry(k, &mut zip).await.is_err() {
                return;
            }
        }
        let _ = job.tx.send(Ok(zip.finish())).await;
    });
    let stream = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|i| (i, rx)) });
    StreamBody::new(stream.map(|r| r.map(hyper::body::Frame::data))).boxed_unsync()
}

impl ZipJob {
    async fn feed_entry(&self, key: &str, zip: &mut ZipWriter) -> Result<(), ()> {
        let req = ServerReq::s3("GET", &key_path(&self.bucket, key));
        let mut obj = match self.server.stream(&self.who, req).await {
            Ok(o) if (200..300).contains(&o.status) => o,
            _ => {
                let _ = self.tx.send(Err(std::io::Error::other(format!("unable to read {}", key)))).await;
                return Err(());
            }
        };
        let entry = key.rsplit('/').next().unwrap_or(key);
        self.tx.send(Ok(zip.start_entry(entry))).await.map_err(|_| ())?;
        while let Some(chunk) = obj.body.recv().await {
            let out = chunk.map(|c| zip.write(&c));
            let failed = out.is_err();
            self.tx.send(out).await.map_err(|_| ())?;
            if failed {
                return Err(());
            }
        }
        self.tx.send(Ok(zip.finish_entry())).await.map_err(|_| ())
    }
}

/// download_multiple answers `POST /buckets/{bucket_name}/objects/download-multiple`: a zip of the objects.
pub async fn download_multiple(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "objectList").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let Some(list) = v.as_array() else {
        return Ok(super::go_api::bad_body("objectList", "json: cannot unmarshal object into Go value of type []string"));
    };
    let keys: Vec<String> = list.iter().filter_map(Value::as_str).map(String::from).collect();
    if let Err(r) = open_all(app, who, bucket, &keys).await {
        return Ok(r);
    }
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);
    let job = ZipJob { server: app.server.clone(), who: who.clone(), bucket: bucket.to_string(), tx };
    let body = zip_body(job, keys, rx);
    let mut resp = http::with_body(200, "application/zip", body);
    http::set_header(&mut resp, "Content-Disposition", "attachment; filename=\"download.zip\"");
    Ok(resp)
}

// ---- shared object ---------------------------------------------------------------------------------------

fn decode_link(token: &str) -> BackendResult<String> {
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let raw = engine.decode(token.as_bytes()).map_err(|_| {
        let at = token.bytes().position(|b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).unwrap_or(token.len());
        BackendError { status: 500, message: DEFAULT_MESSAGE.into(), detail: format!("illegal base64 data at input byte {}", at) }
    })?;
    String::from_utf8(raw).map_err(|_| BackendError::bad_request("invalid link"))
}

/// shared_error is the Go error body of a bad shared link (JSON, but served as octet-stream).
fn shared_error(e: BackendError) -> Resp {
    let body = serde_json::to_vec(&json!({ "message": e.message, "detailedMessage": e.detail })).unwrap_or_default();
    http::with_body(e.status, "application/octet-stream", http::full_body(body))
}

/// shared_download answers `GET /download-shared-object/{url}` (public): streams the presigned object.
pub async fn shared_download(app: &ConsoleApp, token: &str) -> Resp {
    let url = match decode_link(token) {
        Ok(u) => u,
        Err(e) => return shared_error(e),
    };
    let anonymous = Identity::default();
    let obj = match app.server.stream(&anonymous, ServerReq::url(&url)).await {
        Ok(o) => o,
        Err(e) => return super::go_api::failed(e),
    };
    let status = obj.status;
    let mut resp = http::with_body(status, "application/octet-stream", super::object_api::stream_body(obj.body));
    let name = url.split('?').next().unwrap_or("").rsplit('/').next().unwrap_or("");
    let name = percent_encoding::percent_decode_str(name).decode_utf8_lossy().into_owned();
    http::set_header(&mut resp, "Content-Disposition", &format!("attachment; filename=\"{}\"", name));
    for (k, v) in obj.headers.iter().filter(|(k, _)| matches!(k.to_lowercase().as_str(), "content-disposition" | "content-length")) {
        if let Ok(name) = hyper::header::HeaderName::from_bytes(k.as_bytes()) {
            if let Ok(val) = hyper::header::HeaderValue::from_str(v) {
                resp.headers_mut().insert(name, val);
            }
        }
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_go_durations() {
        assert_eq!(parse_duration("1h"), Some(3600));
        assert_eq!(parse_duration("1h30m"), Some(5400));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("x"), None);
        assert_eq!(parse_duration("10"), None);
    }

    #[test]
    fn link_decoding_reports_the_bad_byte() {
        let e = decode_link("aHR0cDovL2V4YW1wbGUvYQ==").unwrap_err();
        assert_eq!(e.detail, "illegal base64 data at input byte 22");
        assert_eq!(decode_link("aHR0cDovL2V4YW1wbGUvYQ").unwrap(), "http://example/a");
    }
}
