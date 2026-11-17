//! Remote buckets (replication targets) and external bucket listing.
use super::backend::{BackendError, BackendResult};
use super::go_api::{arr, body_json, coded, compact, flag, missing, ok_json, text};
use super::http::{self, ApiResult, Resp};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq, Target};
use super::xml_lite::{blocks, tag};
use serde_json::{json, Value};

/// parse_target splits a target URL into (host:port, secure) like the console (`url.Parse` + scheme).
pub fn parse_target(url: &str, use_tls: bool) -> (String, bool) {
    match url.split_once("://") {
        Some((scheme, rest)) => (rest.trim_end_matches('/').to_string(), scheme.eq_ignore_ascii_case("https")),
        None => (url.trim_end_matches('/').to_string(), use_tls),
    }
}

/// min_len is the go-swagger length validation of a body field.
pub fn min_len(v: &Value, field: &str, min: usize) -> Option<Resp> {
    let n = text(v, field).chars().count();
    (n < min).then(|| coded(422, 604, &format!("{field} in body should be at least {min} chars long")))
}

/// list_targets reads the replication targets of a bucket ("" = all buckets).
pub async fn list_targets(app: &ConsoleApp, who: &Identity, bucket: &str) -> BackendResult<Vec<Value>> {
    if !bucket.is_empty() {
        return bucket_targets(app, who, bucket).await;
    }
    let mut all = Vec::new();
    for b in app.backend.list_buckets().await? {
        if let Ok(mut t) = bucket_targets(app, who, &b.name).await {
            all.append(&mut t);
        }
    }
    Ok(all)
}

async fn bucket_targets(app: &ConsoleApp, who: &Identity, bucket: &str) -> BackendResult<Vec<Value>> {
    let req = ServerReq::admin("GET", &format!("/buckets/{bucket}/replication-targets")).q("type", "replication");
    let r = require_ok(app.server.send(who, req).await?)?;
    Ok(serde_json::from_slice::<Vec<Value>>(&r.body).unwrap_or_default())
}

fn health_secs(t: &Value) -> i64 {
    t.get("healthCheckDuration").and_then(Value::as_i64).unwrap_or(0) / 1_000_000_000
}

fn remote_json(t: &Value, full: bool) -> Value {
    let s = |p: &str| t.pointer(p).and_then(Value::as_str).unwrap_or("").to_string();
    let sync = t.get("replicationSync").and_then(Value::as_bool).unwrap_or(false);
    let mut out = json!({
        "accessKey": s("/credentials/accessKey"), "remoteARN": s("/arn"), "service": s("/type"),
        "sourceBucket": s("/sourcebucket"), "targetBucket": s("/targetbucket"), "targetURL": s("/endpoint"),
    });
    if full {
        out["syncMode"] = json!(if sync { "sync" } else { "async" });
        out["bandwidth"] = t.get("bandwidthlimit").cloned().unwrap_or(json!(0));
        out["healthCheckPeriod"] = json!(health_secs(t));
    }
    compact(out)
}

/// list answers `GET /remote-buckets`.
pub async fn list(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let targets = list_targets(app, who, "").await;
    let targets = targets.map_err(|e| super::server_port::with_context(e, "error listing remote buckets: "))?;
    let items: Vec<Value> = targets.iter().map(|t| remote_json(t, true)).collect();
    let total = items.len();
    ok_json(&compact(json!({ "buckets": arr(items), "total": total })))
}

/// details answers `GET /remote-buckets/{name}`.
pub async fn details(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    let targets = list_targets(app, who, bucket).await?;
    let first = targets.first().ok_or_else(|| BackendError::new(500, "no remote bucket is set for this bucket"))?;
    ok_json(&remote_json(first, false))
}

/// TargetSpec describes a replication target to register.
pub struct TargetSpec {
    pub access_key: String,
    pub secret_key: String,
    pub url: String,
    pub region: String,
    pub target_bucket: String,
    pub sync: bool,
    pub bandwidth: i64,
    pub health_secs: i64,
}

fn spec_of(v: &Value) -> TargetSpec {
    TargetSpec {
        access_key: text(v, "accessKey"),
        secret_key: text(v, "secretKey"),
        url: text(v, "targetURL"),
        region: text(v, "region"),
        target_bucket: text(v, "targetBucket"),
        sync: text(v, "syncMode") == "sync",
        bandwidth: v.get("bandwidth").and_then(Value::as_i64).unwrap_or(0),
        health_secs: v.get("healthCheckPeriod").and_then(Value::as_i64).unwrap_or(0),
    }
}

/// add_target registers the target for the source bucket and returns its ARN.
pub async fn add_target(app: &ConsoleApp, who: &Identity, source: &str, spec: &TargetSpec) -> BackendResult<String> {
    let (endpoint, secure) = parse_target(&spec.url, false);
    let mut target = json!({
        "sourcebucket": source, "endpoint": endpoint, "targetbucket": spec.target_bucket, "secure": secure,
        "credentials": { "accessKey": spec.access_key, "secretKey": spec.secret_key },
        "path": "auto", "api": "s3v4", "type": "replication", "region": spec.region,
        "bandwidthlimit": spec.bandwidth, "replicationSync": spec.sync,
        "healthCheckDuration": spec.health_secs * 1_000_000_000_i64,
    });
    if spec.region.is_empty() {
        target.as_object_mut().map(|m| m.remove("region"));
    }
    let req = ServerReq::admin("PUT", &format!("/buckets/{source}/replication-targets")).body(target.to_string());
    let r = require_ok(app.server.send(who, req).await?)?;
    let reply: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    Ok(reply.get("arn").and_then(Value::as_str).unwrap_or_default().to_string())
}

/// add answers `POST /remote-buckets` (201).
pub async fn add(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    for f in ["accessKey", "secretKey", "targetURL", "sourceBucket", "targetBucket"] {
        if text(&v, f).is_empty() {
            return Ok(missing(f, "body"));
        }
    }
    if let Some(r) = min_len(&v, "accessKey", 3).or_else(|| min_len(&v, "secretKey", 8)) {
        return Ok(r);
    }
    add_target(app, who, &text(&v, "sourceBucket"), &spec_of(&v)).await?;
    Ok(http::empty(201))
}

/// remove answers `DELETE /remote-buckets/{source-bucket-name}/{arn}` (204).
pub async fn remove(app: &ConsoleApp, who: &Identity, bucket: &str, arn: &str) -> ApiResult {
    let req = ServerReq::admin("DELETE", &format!("/buckets/{bucket}/replication-targets")).q("arn", arn);
    let r = app.server.send(who, req).await?;
    if !r.ok() {
        let detail = format!("error deleting remote bucket: {}", r.error_message());
        return Err(BackendError { status: 500, message: super::server_port::DEFAULT_MESSAGE.into(), detail });
    }
    Ok(http::empty(204))
}

fn bucket_row(b: &str) -> Value {
    json!({
        "name": tag(b, "Name"), "creation_date": tag(b, "CreationDate"),
        "details": { "locking": false, "quota": {}, "versioning": false },
        "rw_access": { "read": true, "write": true },
    })
}

/// external answers `POST /list-external-buckets`: the buckets of another S3 endpoint.
pub async fn external(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    if let Some(r) = min_len(&v, "accessKey", 3).or_else(|| min_len(&v, "secretKey", 8)) {
        return Ok(r);
    }
    if text(&v, "targetURL").is_empty() {
        return Ok(missing("targetURL", "body"));
    }
    let (endpoint, secure) = parse_target(&text(&v, "targetURL"), flag(&v, "useTLS"));
    let target = Target {
        endpoint,
        secure,
        access_key: text(&v, "accessKey"),
        secret_key: text(&v, "secretKey"),
        region: text(&v, "region"),
    };
    let r = require_ok(app.server.send(who, ServerReq::s3("GET", "").to(target)).await?)?;
    let items: Vec<Value> = blocks(&r.text(), "Bucket").iter().map(|b| bucket_row(b)).collect();
    let total = items.len();
    ok_json(&compact(json!({ "buckets": arr(items), "total": total })))
}
