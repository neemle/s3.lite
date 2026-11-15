//! Identity provider configuration (OpenID / LDAP) and LDAP policy entities, driven through the server's
//! `idp-config` admin API.
use super::backend::{BackendError, BackendResult};
use super::go_api::{arr, body_json, compact, ok_json, text};
use super::http::{self, ApiResult};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq, ServerResp, DEFAULT_MESSAGE};
use serde_json::{json, Value};

fn check_type(kind: &str) -> BackendResult<()> {
    match kind {
        "ldap" | "openid" => Ok(()),
        _ => Err(BackendError { status: 500, message: DEFAULT_MESSAGE.into(), detail: "IDP type must be one of [ldap openid]".into() }),
    }
}

fn flag_of(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn info_rows(v: &Value) -> Value {
    let rows: Vec<Value> = v
        .get("info")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|i| compact(json!({ "key": text(i, "key"), "value": text(i, "value"), "isCfg": flag_of(i, "isCfg"), "isEnv": flag_of(i, "isEnv") })))
        .collect();
    arr(rows)
}

fn config_row(v: &Value) -> Value {
    compact(json!({
        "name": text(v, "name"), "type": text(v, "type"), "enabled": v.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        "info": info_rows(v),
    }))
    .tap_info(info_rows(v))
}

trait TapInfo {
    fn tap_info(self, info: Value) -> Value;
}

impl TapInfo for Value {
    /// info is always present (a nil Go slice renders as null).
    fn tap_info(mut self, info: Value) -> Value {
        self["info"] = info;
        self
    }
}

/// list answers `GET /idp/{type}`.
pub async fn list(app: &ConsoleApp, who: &Identity, kind: &str) -> ApiResult {
    check_type(kind)?;
    let r = require_ok(app.server.send(who, ServerReq::admin("GET", &format!("/idp-config/{}", kind))).await?)?;
    let plain = app.server.open(who, &r.body)?;
    let items: Vec<Value> = serde_json::from_slice::<Vec<Value>>(&plain).unwrap_or_default();
    ok_json(&json!({ "results": arr(items.iter().map(config_row).collect()) }))
}

/// get answers `GET /idp/{type}/{name}`.
pub async fn get(app: &ConsoleApp, who: &Identity, kind: &str, name: &str) -> ApiResult {
    check_type(kind)?;
    let r = require_ok(app.server.send(who, ServerReq::admin("GET", &format!("/idp-config/{}/{}", kind, name))).await?)?;
    let plain = app.server.open(who, &r.body)?;
    let v: Value = serde_json::from_slice(&plain).unwrap_or(Value::Null);
    ok_json(&config_row(&v))
}

fn restart(r: &ServerResp) -> bool {
    r.header("x-minio-config-applied").map(|v| v != "true").unwrap_or(false)
}

async fn put_config(app: &ConsoleApp, who: &Identity, req: (&str, &str, &str), input: &str, update: bool) -> BackendResult<bool> {
    let (kind, name, _) = req;
    check_type(kind)?;
    let method = if update { "POST" } else { "PUT" };
    let sealed = app.server.seal(who, input.as_bytes())?;
    let r = ServerReq::admin(method, &format!("/idp-config/{}/{}", kind, name)).body(sealed);
    Ok(restart(&require_ok(app.server.send(who, r).await?)?))
}

/// create answers `POST /idp/{type}` (201).
pub async fn create(app: &ConsoleApp, who: &Identity, kind: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let name = match text(&v, "name") {
        n if n.is_empty() => "_".to_string(),
        n => n,
    };
    let restart = put_config(app, who, (kind, &name, ""), &text(&v, "input"), false).await?;
    Ok(http::json(201, &compact(json!({ "restart": restart }))))
}

/// update answers `PUT /idp/{type}/{name}`.
pub async fn update(app: &ConsoleApp, who: &Identity, kind: &str, name: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let restart = put_config(app, who, (kind, name, ""), &text(&v, "input"), true).await?;
    ok_json(&compact(json!({ "restart": restart })))
}

/// remove answers `DELETE /idp/{type}/{name}`.
pub async fn remove(app: &ConsoleApp, who: &Identity, kind: &str, name: &str) -> ApiResult {
    check_type(kind)?;
    let r = require_ok(app.server.send(who, ServerReq::admin("DELETE", &format!("/idp-config/{}/{}", kind, name))).await?)?;
    ok_json(&compact(json!({ "restart": restart(&r) })))
}

fn strings_of(v: &Value, key: &str) -> Vec<String> {
    v.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

fn mapping(items: Option<&Value>, key: &str, out_key: &str) -> Value {
    let rows: Vec<Value> = items
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|m| json!({ out_key: text(m, key), "policies": names(m, "policies") }))
        .collect();
    arr(rows)
}

/// ldap_entities answers `POST /ldap-entities`: the LDAP users, groups and policies with their policy mappings.
pub async fn ldap_entities(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let mut req = ServerReq::admin("GET", "/idp/ldap/policy-entities");
    for (field, q) in [("users", "user"), ("groups", "group"), ("policies", "policy")] {
        for item in strings_of(&v, field) {
            req = req.q(q, &item);
        }
    }
    let r = require_ok(app.server.send(who, req).await?)?;
    let res: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    ok_json(&compact(json!({
        "timestamp": text(&res, "timestamp"),
        "users": mapping(res.get("userMappings"), "user", "user"),
        "groups": mapping(res.get("groupMappings"), "group", "group"),
        "policies": policy_rows(res.get("policyMappings")),
    })))
}

fn names(v: &Value, key: &str) -> Value {
    arr(strings_of(v, key).into_iter().map(Value::from).collect())
}

fn policy_rows(items: Option<&Value>) -> Value {
    let rows: Vec<Value> = items
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|p| json!({ "policy": text(p, "policy"), "users": names(p, "users"), "groups": names(p, "groups") }))
        .collect();
    arr(rows)
}
