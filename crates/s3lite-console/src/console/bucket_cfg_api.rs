//! Bucket settings: retention, versioning, tags, access policy, quota and encryption (S3 / admin API calls made
//! with the session credentials; the server authorizes them).
use super::backend::{BackendError, BackendResult};
use super::go_api::{bad_body, body_json, compact, flag, missing, ok_json, text};
use super::http::{self, ApiResult, Resp};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq, ServerResp};
use super::xml_lite::{blocks, element, tag};
use serde_json::{json, Map, Value};

const NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

/// sub_get is `GET /{bucket}?{sub}`.
pub async fn sub_get(app: &ConsoleApp, who: &Identity, bucket: &str, sub: &str) -> BackendResult<ServerResp> {
    app.server.send(who, ServerReq::s3("GET", bucket).q(sub, "")).await
}

/// sub_put is `PUT /{bucket}?{sub}` with an XML (or JSON) document; a failure becomes the console error.
pub async fn sub_put(app: &ConsoleApp, who: &Identity, bucket: &str, sub: &str, doc: String) -> BackendResult<()> {
    let req = ServerReq::s3("PUT", bucket).q(sub, "").body(doc);
    require_ok(app.server.send(who, req).await?).map(|_| ())
}

/// empty_json is the Go reply of handlers that return no payload but declare JSON (200, empty body).
pub fn empty_json() -> Resp {
    http::with_body(200, "application/json", http::full_body(bytes::Bytes::new()))
}

// ---- retention -------------------------------------------------------------------------------------------

fn retention_json(xml: &str) -> Value {
    let (days, years) = (tag(xml, "Days"), tag(xml, "Years"));
    let (unit, validity) = if years.is_empty() { ("days", days) } else { ("years", years) };
    if tag(xml, "Mode").is_empty() {
        return json!({});
    }
    json!({ "mode": tag(xml, "Mode").to_lowercase(), "unit": unit, "validity": validity.parse::<i64>().unwrap_or(0) })
}

/// get_retention answers `GET /buckets/{bucket_name}/retention`.
pub async fn get_retention(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    let r = sub_get(app, who, bucket, "object-lock").await?;
    if r.error_code() == "ObjectLockConfigurationNotFoundError" {
        let known = app.backend.bucket_info(bucket).await;
        known.map_err(|e| BackendError { status: 500, message: super::server_port::DEFAULT_MESSAGE.into(), detail: e.message })?;
        return ok_json(&json!({}));
    }
    ok_json(&retention_json(&require_ok(r)?.text()))
}

fn retention_doc(mode: &str, unit: &str, validity: i64) -> String {
    let period = element(if unit == "years" { "Years" } else { "Days" }, &validity.to_string());
    let rule = format!("<Rule><DefaultRetention>{}{}</DefaultRetention></Rule>", element("Mode", &mode.to_uppercase()), period);
    format!("<ObjectLockConfiguration xmlns=\"{NS}\"><ObjectLockEnabled>Enabled</ObjectLockEnabled>{rule}</ObjectLockConfiguration>")
}

/// set_retention answers `PUT /buckets/{bucket_name}/retention`.
pub async fn set_retention(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let (mode, unit) = (text(&v, "mode"), text(&v, "unit"));
    if mode.is_empty() {
        return Ok(missing("mode", "body"));
    }
    if unit.is_empty() {
        return Ok(missing("unit", "body"));
    }
    let validity = v.get("validity").and_then(Value::as_i64).unwrap_or(0);
    sub_put(app, who, bucket, "object-lock", retention_doc(&mode, &unit, validity)).await?;
    Ok(http::empty(200))
}

// ---- versioning ------------------------------------------------------------------------------------------

fn versioning_json(xml: &str) -> Value {
    let prefixes: Vec<Value> = blocks(xml, "Prefix").iter().map(|p| json!({ "prefix": p })).collect();
    compact(json!({
        "status": tag(xml, "Status"),
        "MFADelete": tag(xml, "MFADelete"),
        "excludeFolders": tag(xml, "ExcludeFolders") == "true",
        "excludedPrefixes": prefixes,
    }))
}

/// get_versioning answers `GET /buckets/{bucket_name}/versioning`.
pub async fn get_versioning(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    let xml = require_ok(sub_get(app, who, bucket, "versioning").await?)?.text();
    let mut out = versioning_json(&xml);
    out["excludedPrefixes"] = out.get("excludedPrefixes").cloned().unwrap_or_else(|| json!([]));
    ok_json(&out)
}

fn versioning_doc(v: &Value) -> String {
    let status = if flag(v, "enabled") { "Enabled" } else { "Suspended" };
    let mut doc = format!("<VersioningConfiguration xmlns=\"{}\">{}", NS, element("Status", status));
    if flag(v, "excludeFolders") {
        doc += "<ExcludeFolders>true</ExcludeFolders>";
    }
    for p in v.get("excludePrefixes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        doc += &format!("<ExcludedPrefixes>{}</ExcludedPrefixes>", element("Prefix", p));
    }
    doc + "</VersioningConfiguration>"
}

/// set_versioning answers `PUT /buckets/{bucket_name}/versioning` (201).
pub async fn set_versioning(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let put = sub_put(app, who, bucket, "versioning", versioning_doc(&v)).await;
    put.map_err(|e| super::server_port::with_context(e, "error setting versioning for bucket: "))?;
    Ok(http::empty(201))
}

// ---- tags ------------------------------------------------------------------------------------------------

/// tagging_doc renders a tag set (`{"k":"v"}`) as the S3 Tagging document.
pub fn tagging_doc(tags: &Map<String, Value>) -> String {
    let set: String = tags
        .iter()
        .map(|(k, v)| format!("<Tag>{}{}</Tag>", element("Key", k), element("Value", v.as_str().unwrap_or(""))))
        .collect();
    format!("<Tagging xmlns=\"{NS}\"><TagSet>{set}</TagSet></Tagging>")
}

/// tags_of reads the tags of a Tagging document.
pub fn tags_of(xml: &str) -> Map<String, Value> {
    blocks(xml, "Tag").iter().map(|t| (tag(t, "Key"), json!(tag(t, "Value")))).collect()
}

/// set_tags answers `PUT /buckets/{bucket_name}/tags`.
pub async fn set_tags(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let tags = v.get("tags").and_then(Value::as_object).cloned().unwrap_or_default();
    sub_put(app, who, bucket, "tagging", tagging_doc(&tags)).await?;
    Ok(http::empty(200))
}

// ---- access policy ---------------------------------------------------------------------------------------

/// read_write_policy is the canned public read/write policy (S3 client `policy.BucketPolicyReadWrite`).
pub fn read_write_policy(bucket: &str) -> String {
    let acts = r#"["s3:AbortMultipartUpload","s3:DeleteObject","s3:GetObject","s3:ListMultipartUploadParts","s3:PutObject"]"#;
    let bucket_acts = r#"["s3:GetBucketLocation","s3:ListBucket","s3:ListBucketMultipartUploads"]"#;
    let p = r#""Effect":"Allow","Principal":{"AWS":["*"]}"#;
    format!(
        r#"{{"Statement":[{{"Action":{acts},{p},"Resource":["arn:aws:s3:::{bucket}/*"]}},{{"Action":{bucket_acts},{p},"Resource":["arn:aws:s3:::{bucket}"]}}],"Version":"2012-10-17"}}"#
    )
}

/// access_of classifies a stored bucket policy like the console does (PRIVATE / PUBLIC / CUSTOM).
pub fn access_of(bucket: &str, policy: &str) -> &'static str {
    if policy.trim().is_empty() {
        "PRIVATE"
    } else if policy == read_write_policy(bucket) {
        "PUBLIC"
    } else {
        "CUSTOM"
    }
}

/// bucket_policy reads the stored bucket policy ("" when none).
pub async fn bucket_policy(app: &ConsoleApp, who: &Identity, bucket: &str) -> BackendResult<String> {
    let r = sub_get(app, who, bucket, "policy").await?;
    if r.error_code() == "NoSuchBucketPolicy" {
        return Ok(String::new());
    }
    Ok(require_ok(r)?.text())
}

async fn apply_access(app: &ConsoleApp, who: &Identity, bucket: &str, access: &str, def: &str) -> BackendResult<String> {
    match access {
        "PRIVATE" => {
            let r = app.server.send(who, ServerReq::s3("DELETE", bucket).q("policy", "")).await?;
            require_ok(r)?;
            Ok(String::new())
        }
        "PUBLIC" => {
            let doc = read_write_policy(bucket);
            sub_put(app, who, bucket, "policy", doc.clone()).await?;
            Ok(doc)
        }
        _ => {
            sub_put(app, who, bucket, "policy", def.to_string()).await?;
            Ok(def.to_string())
        }
    }
}

/// bucket_info_json is the console `bucket` model: access, tags and creation date of one bucket.
pub async fn bucket_info_json(app: &ConsoleApp, who: &Identity, bucket: &str) -> BackendResult<Value> {
    let entry = app.backend.bucket_info(bucket).await?;
    let policy = bucket_policy(app, who, bucket).await?;
    let tags_resp = sub_get(app, who, bucket, "tagging").await?;
    let tags = if tags_resp.ok() { tags_of(&tags_resp.text()) } else { Map::new() };
    let mut details = Map::new();
    if !tags.is_empty() {
        details.insert("tags".into(), Value::Object(tags));
    }
    Ok(compact(json!({
        "name": bucket,
        "access": access_of(bucket, &policy),
        "definition": policy,
        "creation_date": entry.created,
        "details": details,
    }))
    .tap_details())
}

trait TapDetails {
    fn tap_details(self) -> Value;
}

impl TapDetails for Value {
    /// details is always present, even when empty (Go struct pointer).
    fn tap_details(mut self) -> Value {
        if self.get("details").is_none() {
            self["details"] = json!({});
        }
        self
    }
}

/// info answers `GET /buckets/{name}`.
pub async fn info(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    super::authz::require(app, who, &super::iam_port::Access::s3("s3:ListBucket", bucket, "")).await?;
    ok_json(&bucket_info_json(app, who, bucket).await?)
}

/// set_policy answers `PUT /buckets/{name}/set-policy`.
pub async fn set_policy(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let access = text(&v, "access");
    if access.is_empty() {
        return Ok(missing("access", "body"));
    }
    apply_access(app, who, bucket, &access, &text(&v, "definition")).await?;
    ok_json(&bucket_info_json(app, who, bucket).await?)
}

// ---- quota -----------------------------------------------------------------------------------------------

/// quota_json is the console quota model of a bucket: `{}` when no quota is set.
pub async fn quota_json(app: &ConsoleApp, who: &Identity, bucket: &str) -> BackendResult<Value> {
    let r = require_ok(app.server.send(who, ServerReq::admin("GET", &format!("/buckets/{bucket}/quota"))).await?)?;
    let q: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    let quota = q.get("quota").and_then(Value::as_u64).unwrap_or(0);
    Ok(if quota == 0 { json!({}) } else { json!({ "quota": quota, "type": "hard" }) })
}

/// list_details is the `details` of a bucket in the bucket list: quota, tags and the versioning state.
pub async fn list_details(app: &ConsoleApp, who: &Identity, bucket: &str) -> Value {
    let mut details = Map::new();
    details.insert("quota".into(), quota_json(app, who, bucket).await.unwrap_or_else(|_| json!({})));
    add_tags_detail(app, who, bucket, &mut details).await;
    add_locking_detail(app, who, bucket, &mut details).await;
    add_versioning_detail(app, who, bucket, &mut details).await;
    Value::Object(details)
}

/// add_tags_detail adds the `tags` of a bucket to its list details when it has any.
async fn add_tags_detail(app: &ConsoleApp, who: &Identity, bucket: &str, details: &mut Map<String, Value>) {
    let Ok(r) = sub_get(app, who, bucket, "tagging").await else { return };
    let tags = if r.ok() { tags_of(&r.text()) } else { Map::new() };
    if !tags.is_empty() {
        details.insert("tags".into(), Value::Object(tags));
    }
}

/// add_locking_detail adds `locking` to the list details of a bucket with object lock enabled.
async fn add_locking_detail(app: &ConsoleApp, who: &Identity, bucket: &str, details: &mut Map<String, Value>) {
    if let Ok(r) = sub_get(app, who, bucket, "object-lock").await
        && tag(&r.text(), "ObjectLockEnabled") == "Enabled"
    {
        details.insert("locking".into(), json!(true));
    }
}

/// add_versioning_detail adds `versioning` or `versioningSuspended` to the list details of a versioned bucket.
async fn add_versioning_detail(app: &ConsoleApp, who: &Identity, bucket: &str, details: &mut Map<String, Value>) {
    let Ok(r) = sub_get(app, who, bucket, "versioning").await else { return };
    match tag(&r.text(), "Status").as_str() {
        "Enabled" => details.insert("versioning".into(), json!(true)),
        "Suspended" => details.insert("versioningSuspended".into(), json!(true)),
        _ => None,
    };
}

/// get_quota answers `GET /buckets/{name}/quota`.
pub async fn get_quota(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    ok_json(&quota_json(app, who, bucket).await?)
}

/// set_quota answers `PUT /buckets/{name}/quota`.
pub async fn set_quota(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let amount = if flag(&v, "enabled") { v.get("amount").and_then(Value::as_u64).unwrap_or(0) } else { 0 };
    let body = json!({ "quota": amount, "quotatype": "hard" }).to_string();
    let req = ServerReq::admin("PUT", &format!("/buckets/{bucket}/quota")).body(body);
    require_ok(app.server.send(who, req).await?)?;
    Ok(empty_json())
}

// ---- encryption ------------------------------------------------------------------------------------------

fn encryption_doc(kind: &str, key_id: &str) -> Result<String, Resp> {
    let rule = match kind {
        "sse-s3" => "<SSEAlgorithm>AES256</SSEAlgorithm>".to_string(),
        "sse-kms" => format!("<SSEAlgorithm>aws:kms</SSEAlgorithm>{}", element("KMSMasterKeyID", key_id)),
        _ => return Err(bad_body("body", "invalid encryption type")),
    };
    let rule = format!("<Rule><ApplyServerSideEncryptionByDefault>{rule}</ApplyServerSideEncryptionByDefault></Rule>");
    Ok(format!("<ServerSideEncryptionConfiguration xmlns=\"{NS}\">{rule}</ServerSideEncryptionConfiguration>"))
}

/// enable_encryption answers `POST /buckets/{bucket_name}/encryption/enable`.
pub async fn enable_encryption(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let doc = match encryption_doc(&text(&v, "encType"), &text(&v, "kmsKeyID")) {
        Ok(d) => d,
        Err(r) => return Ok(r),
    };
    sub_put(app, who, bucket, "encryption", doc).await?;
    Ok(http::empty(200))
}

/// disable_encryption answers `POST /buckets/{bucket_name}/encryption/disable`.
pub async fn disable_encryption(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    require_ok(app.server.send(who, ServerReq::s3("DELETE", bucket).q("encryption", "")).await?)?;
    Ok(http::empty(200))
}

/// encryption_info answers `GET /buckets/{bucket_name}/encryption/info`.
pub async fn encryption_info(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    let r = sub_get(app, who, bucket, "encryption").await?;
    if r.error_code() == "ServerSideEncryptionConfigurationNotFoundError" {
        return Err(BackendError {
            status: 404,
            message: "The server side encryption configuration was not found".into(),
            detail: "error server side encryption configuration not found".into(),
        });
    }
    let xml = require_ok(r)?.text();
    ok_json(&compact(json!({ "algorithm": tag(&xml, "SSEAlgorithm"), "kmsMasterKeyID": tag(&xml, "KMSMasterKeyID") })))
}

/// max_share_exp answers `GET /buckets/max-share-exp`: the session lifetime in seconds.
pub fn max_share_exp(app: &ConsoleApp) -> Resp {
    http::json(200, &json!({ "exp": app.sessions.ttl().as_secs() }))
}
