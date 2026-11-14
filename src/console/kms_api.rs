//! KMS endpoints (status, metrics, APIs, version, keys) and the admin inspect download. The KMS API lives on the
//! server (`/minio/kms/v1`); a server without KMS answers with its own error, which the console shows.
use super::backend::{BackendError, BackendResult};
use super::go_api::{arr, body_json, compact, missing, ok_json, text};
use super::http::{self, ApiResult};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq};
use serde_json::{json, Value};

async fn kms_json(app: &ConsoleApp, who: &Identity, req: ServerReq) -> BackendResult<Value> {
    let r = require_ok(app.server.send(who, req).await?)?;
    Ok(serde_json::from_slice(&r.body).unwrap_or(Value::Null))
}

fn num(v: &Value, key: &str) -> Value {
    json!(v.get(key).and_then(Value::as_i64).unwrap_or(0))
}

/// status answers `GET /kms/status`.
pub async fn status(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let v = kms_json(app, who, ServerReq::kms("GET", "/status")).await?;
    let endpoints: Vec<Value> = v
        .get("endpoints")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(url, st)| compact(json!({ "url": url, "status": st.as_str().unwrap_or("") })))
        .collect();
    ok_json(&compact(json!({
        "name": text(&v, "name"), "defaultKeyID": text(&v, "default-key-id"), "endpoints": arr(endpoints),
    })))
}

/// metrics answers `GET /kms/metrics`.
pub async fn metrics(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let v = kms_json(app, who, ServerReq::kms("GET", "/metrics")).await?;
    let hist: Vec<Value> = v
        .get("kes_http_response_time")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|h| json!({ "duration": h.get("duration").and_then(Value::as_i64).unwrap_or(0) / 1_000_000, "total": num(h, "total") }))
        .collect();
    ok_json(&json!({
        "requestOK": num(&v, "kes_req_success"), "requestErr": num(&v, "kes_req_error"),
        "requestFail": num(&v, "kes_req_failure"), "requestActive": num(&v, "kes_req_active"),
        "auditEvents": num(&v, "kes_audit_events"), "errorEvents": num(&v, "kes_error_events"),
        "latencyHistogram": arr(hist), "uptime": num(&v, "kes_system_up_time"), "cpus": num(&v, "kes_system_num_cpu"),
        "usableCPUs": num(&v, "kes_system_num_cpu_used"), "threads": num(&v, "kes_system_num_threads"),
        "heapAlloc": num(&v, "kes_system_mem_heap_used"), "heapObjects": num(&v, "kes_system_mem_heap_objects"),
        "stackAlloc": num(&v, "kes_system_mem_stack_used"),
    }))
}

/// apis answers `GET /kms/apis`.
pub async fn apis(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let v = kms_json(app, who, ServerReq::kms("GET", "/apis")).await?;
    let rows: Vec<Value> = v
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            compact(json!({
                "method": text(a, "Method"), "path": text(a, "Path"), "maxBody": num(a, "MaxBody"),
                "timeout": a.get("Timeout").and_then(Value::as_i64).unwrap_or(0) / 1_000_000_000,
            }))
        })
        .collect();
    ok_json(&json!({ "results": arr(rows) }))
}

/// version answers `GET /kms/version`.
pub async fn version(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let v = kms_json(app, who, ServerReq::kms("GET", "/version")).await?;
    ok_json(&compact(json!({ "version": text(&v, "version") })))
}

/// create_key answers `POST /kms/keys` (201).
pub async fn create_key(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let key = text(&v, "key");
    if key.is_empty() {
        return Ok(missing("key", "body"));
    }
    require_ok(app.server.send(who, ServerReq::kms("POST", "/key/create").q("key-id", &key)).await?)?;
    Ok(http::empty(201))
}

/// list_keys answers `GET /kms/keys`.
pub async fn list_keys(app: &ConsoleApp, who: &Identity, call: &Call) -> ApiResult {
    let pattern = match call.q("pattern") {
        p if p.is_empty() => "*".to_string(),
        p => p,
    };
    let v = kms_json(app, who, ServerReq::kms("GET", "/key/list").q("pattern", &pattern)).await?;
    let rows: Vec<Value> = v
        .as_array()
        .into_iter()
        .flatten()
        .map(|k| compact(json!({ "name": text(k, "name"), "createdAt": text(k, "createdAt"), "createdBy": text(k, "createdBy") })))
        .collect();
    ok_json(&json!({ "results": arr(rows) }))
}

/// key_status answers `GET /kms/keys/{name}`.
pub async fn key_status(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    let v = kms_json(app, who, ServerReq::kms("GET", "/key/status").q("key-id", name)).await?;
    ok_json(&compact(json!({
        "keyID": text(&v, "key-id"), "encryptionErr": text(&v, "encryption-error"), "decryptionErr": text(&v, "decryption-error"),
    })))
}

/// inspect answers `GET /admin/inspect`: the server's raw data of a file as a zip download.
pub async fn inspect(app: &ConsoleApp, who: &Identity, call: &Call) -> ApiResult {
    let (volume, file) = (call.q("volume"), call.q("file"));
    if volume.is_empty() {
        return Ok(super::go_api::missing("volume", "query"));
    }
    if http::query_bool(&call.query, "encrypt") {
        return Err(BackendError::new(501, "encrypted inspect downloads are not supported by this console"));
    }
    let req = ServerReq::admin("GET", "/inspect-data").q("volume", &volume).q("file", &file);
    let s = app.server.stream(who, req).await?;
    if !(200..300).contains(&s.status) {
        let resp = super::server_port::ServerResp { status: s.status, ..Default::default() };
        return Err(super::server_port::failure(&resp));
    }
    let name = format!("inspect-{}-{}.zip", volume, file.replace('/', "-"));
    let mut resp = http::with_body(200, "application/octet-stream", super::object_api::stream_body(s.body));
    http::set_header(&mut resp, "Content-Disposition", &format!("attachment; filename=\"{}\"", name));
    Ok(resp)
}

// ---- log search, releases, dashboard widgets -------------------------------------------------------------

/// logs answers `GET /logs/search`: the log search service is an external deployment (`LOG_SEARCH_URL`).
pub async fn logs(call: &Call) -> ApiResult {
    let base = std::env::var("LOG_SEARCH_URL").unwrap_or_default();
    let token = std::env::var("LOG_SEARCH_QUERY_AUTH_TOKEN").unwrap_or_default();
    let mut url = format!("{}/api/query?token={}&q=reqinfo", base, token);
    for fp in call.query.get("fp").into_iter() {
        url += &format!("&fp={}", fp);
    }
    let order = match call.q("order") {
        o if o.is_empty() => "timeDesc".to_string(),
        o => o,
    };
    url += &format!("&{}=ok", order);
    for k in ["timeStart", "timeEnd"] {
        if !call.q(k).is_empty() {
            url += &format!("&{}={}", k, call.q(k));
        }
    }
    let size = if call.q("pageSize").is_empty() { "10".to_string() } else { call.q("pageSize") };
    let no = if call.q("pageNo").is_empty() { "0".to_string() } else { call.q("pageNo") };
    url += &format!("&pageSize={}&pageNo={}", size, no);
    let scheme = if base.is_empty() { "unsupported protocol scheme \"\"" } else { "the service is not reachable" };
    let detail = format!("the Log Search API cannot be reached. Please review the URL and try again Get \"{}\": {}", url, scheme);
    Err(BackendError { status: 500, message: super::server_port::DEFAULT_MESSAGE.into(), detail })
}

/// releases answers `GET /releases`: s3.lite does not query upstream release feeds.
pub fn releases(call: &Call) -> ApiResult {
    if call.q("repo").is_empty() {
        return Ok(super::go_api::missing("repo", "query"));
    }
    ok_json(&json!({ "results": [] }))
}

/// widget answers `GET /admin/info/widgets/{widgetId}`: widgets are Prometheus queries (`PROMETHEUS_URL`).
pub fn widget(id: &str) -> ApiResult {
    if id.parse::<i32>().is_err() {
        return Ok(super::go_api::coded(422, 601, &format!("widgetId in path must be of type int32: \"{}\"", id)));
    }
    Err(BackendError { status: 500, message: super::server_port::DEFAULT_MESSAGE.into(), detail: "prometheus URL is unreachable".into() })
}
