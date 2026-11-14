//! Bucket endpoints: list/make/info/delete plus the read-only settings the Angular app asks for.
use super::authz;
use super::backend::{BackendError, BucketEntry, MakeBucketReq};
use super::http::{self, Resp};
use super::iam_port::{Access, Identity};
use super::router::{Call, ConsoleApp};
use serde_json::{json, Value};

const MAKE_BUCKET_LIMIT: usize = 1 << 20;

/// bucket_json is the console `bucket` model of the bucket list.
pub fn bucket_json(b: &BucketEntry, rw: (bool, bool), details: Value) -> Value {
    let mut out = json!({
        "name": b.name,
        "creation_date": b.created,
        "details": details,
    });
    if rw.0 || rw.1 {
        out["rw_access"] = json!({ "read": rw.0, "write": rw.1 });
    }
    out
}

async fn rw_access(app: &ConsoleApp, who: &Identity, bucket: &str) -> (bool, bool) {
    let read = app.iam.allowed(who, &Access::s3("s3:GetObject", bucket, "x")).await;
    let write = app.iam.allowed(who, &Access::s3("s3:PutObject", bucket, "x")).await;
    (read, write)
}

fn failed(e: BackendError) -> Resp {
    http::api_error(&e)
}

/// visible keeps the buckets the identity may list (everything for the owner).
async fn visible(app: &ConsoleApp, who: &Identity, all: Vec<BucketEntry>) -> Vec<BucketEntry> {
    let mut out = Vec::with_capacity(all.len());
    for b in all {
        if app.iam.allowed(who, &Access::s3("s3:ListBucket", &b.name, "")).await {
            out.push(b);
        }
    }
    out
}

/// list answers `GET /buckets`.
pub async fn list(app: &ConsoleApp, who: &Identity) -> Resp {
    match app.backend.list_buckets().await {
        Ok(v) => {
            let v = visible(app, who, v).await;
            let mut items = Vec::with_capacity(v.len());
            for b in &v {
                let details = super::bucket_cfg_api::list_details(app, who, &b.name).await;
                items.push(bucket_json(b, rw_access(app, who, &b.name).await, details));
            }
            http::json(200, &super::go_api::compact(json!({ "buckets": super::go_api::arr(items.clone()), "total": items.len() })))
        }
        Err(e) => failed(e),
    }
}

async fn make_request(call: &mut Call) -> Result<MakeBucketReq, BackendError> {
    let raw = call.read_body(MAKE_BUCKET_LIMIT).await?;
    let v: Value =
        serde_json::from_slice(&raw).map_err(|_| BackendError::bad_request("invalid make bucket request"))?;
    let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    if name.is_empty() {
        return Err(BackendError::bad_request("bucket name is required"));
    }
    if let Some(bad) = v.get("versioning").filter(|x| !x.is_object() && !x.is_null()) {
        let kind = if bad.is_boolean() { "bool" } else { "value" };
        return Err(BackendError::bad_request(format!(
            "json: cannot unmarshal {} into Go struct field MakeBucketRequest.versioning of type models.SetBucketVersioning",
            kind
        )));
    }
    Ok(MakeBucketReq {
        name,
        locking: v.get("locking").and_then(Value::as_bool).unwrap_or(false),
        versioning: v
            .pointer("/versioning/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// make answers `POST /buckets`.
pub async fn make(app: &ConsoleApp, who: &Identity, call: &mut Call) -> Resp {
    let req = match make_request(call).await {
        Ok(r) => r,
        Err(e) if e.message.starts_with("json:") => return super::go_api::bad_body("body", &e.message),
        Err(e) => return failed(e),
    };
    if let Err(e) = authz::require(app, who, &Access::s3("s3:CreateBucket", &req.name, "")).await {
        return failed(e);
    }
    match app.backend.make_bucket(&req).await {
        Ok(()) => http::json(200, &json!({ "bucketName": req.name })),
        Err(e) if e.detail.starts_with("BucketAlready") => {
            failed(BackendError { status: 400, message: "Bucket already exists".into(), detail: e.message })
        }
        Err(e) => failed(e),
    }
}

/// delete answers `DELETE /buckets/{name}` (204).
pub async fn delete(app: &ConsoleApp, name: &str) -> Resp {
    if let Err(e) = app.backend.bucket_info(name).await {
        let detail = if e.status == 404 { "The specified bucket does not exist".to_string() } else { e.message };
        let message = super::server_port::DEFAULT_MESSAGE.to_string();
        return failed(BackendError { status: if e.status == 404 { 404 } else { 500 }, message, detail });
    }
    match app.backend.delete_bucket(name).await {
        Ok(()) => http::empty(204),
        Err(e) => failed(e),
    }
}

/// versioning answers `GET /buckets/{bucket_name}/versioning`.
pub async fn versioning(app: &ConsoleApp, name: &str) -> Resp {
    match app.backend.bucket_info(name).await {
        Ok(b) => http::json(
            200,
            &json!({ "status": if b.versioning { "Enabled" } else { "" }, "MFADelete": "" }),
        ),
        Err(e) => failed(e),
    }
}

/// object_locking answers `GET /buckets/{bucket_name}/object-locking`.
pub async fn object_locking(app: &ConsoleApp, name: &str) -> Resp {
    match app.backend.bucket_info(name).await {
        Ok(b) => http::json(200, &json!({ "object_locking_enabled": b.locking })),
        Err(e) => failed(e),
    }
}

/// quota answers `GET /buckets/{name}/quota`: no quota is stored by this port yet.
pub async fn quota(app: &ConsoleApp, name: &str) -> Resp {
    match app.backend.bucket_info(name).await {
        Ok(_) => http::json(200, &json!({ "quota": 0, "type": "hard" })),
        Err(e) => failed(e),
    }
}
