//! Server configuration: subsystem list, key/values, reset, export and restart, plus the node list, notification
//! ARNs and notification endpoints (admin API calls made with the session credentials).
use super::backend::{BackendError, BackendResult};
use super::go_api::{arr, body_json, compact, flag, missing, ok_json, text};
use super::http::{self, ApiResult};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq, ServerResp, DEFAULT_MESSAGE};
use base64::Engine;
use serde_json::{json, Value};

/// admin_info reads the server info document (`GET /info`).
pub async fn admin_info(app: &ConsoleApp, who: &Identity) -> BackendResult<Value> {
    let r = require_ok(app.server.send(who, ServerReq::admin("GET", "/info")).await?)?;
    Ok(serde_json::from_slice(&r.body).unwrap_or(Value::Null))
}

/// list answers `GET /configs`: the configurable subsystems.
pub async fn list(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let req = ServerReq::admin("GET", "/help-config-kv").q("subSys", "").q("key", "").q("env", "false");
    let r = require_ok(app.server.send(who, req).await?)?;
    let help: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    let rows: Vec<Value> = help
        .get("keysHelp")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|k| compact(json!({ "key": text(k, "key"), "description": text(k, "description") })))
        .collect();
    let total = rows.len();
    ok_json(&compact(json!({ "configurations": arr(rows), "total": total })))
}

// ---- key/value text --------------------------------------------------------------------------------------

/// split_kv splits `a=b c="d e"` into pairs (a key without `=` has an empty value).
pub fn split_kv(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let (mut tok, mut quoted) = (String::new(), false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => flush_token(&mut tok, &mut out),
            c => tok.push(c),
        }
    }
    flush_token(&mut tok, &mut out);
    out
}

fn flush_token(tok: &mut String, out: &mut Vec<(String, String)>) {
    if tok.is_empty() {
        return;
    }
    let (k, v) = tok.split_once('=').unwrap_or((tok.as_str(), ""));
    out.push((k.to_string(), v.to_string()));
    tok.clear();
}

fn config_json(sub: &str, kvs: &[(String, String)], env: &[(String, String)]) -> Value {
    let rows: Vec<Value> = kvs
        .iter()
        .map(|(k, v)| {
            let suffix = format!("_{}", k.to_uppercase());
            let over = env.iter().find(|(n, _)| n.ends_with(&suffix));
            let mut row = compact(json!({ "key": k, "value": v }));
            if let Some((n, val)) = over {
                row["env_override"] = compact(json!({ "name": n, "value": val }));
            }
            row
        })
        .collect();
    json!({ "name": sub, "key_values": arr(rows) })
}

/// parse_config reads the `GET /get-config-kv` text into console configurations (one per target line).
pub fn parse_config(text: &str) -> Vec<Value> {
    let (mut out, mut env) = (Vec::new(), Vec::new());
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(rest) = line.strip_prefix('#') {
            let rest = rest.trim();
            if let Some((k, v)) = rest.split_once('=') {
                env.push((k.trim().to_string(), v.trim().to_string()));
            }
            continue;
        }
        let (sub, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        out.push(config_json(sub, &split_kv(rest), &env));
        env.clear();
    }
    out
}

async fn sealed_get(app: &ConsoleApp, who: &Identity, req: ServerReq) -> BackendResult<String> {
    let r = require_ok(app.server.send(who, req).await?)?;
    let plain = app.server.open(who, &r.body)?;
    Ok(String::from_utf8_lossy(&plain).into_owned())
}

/// info answers `GET /configs/{name}`.
pub async fn info(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    let req = ServerReq::admin("GET", "/get-config-kv").q("key", name);
    let r = app.server.send(who, req).await?;
    if !r.ok() {
        let status = if r.error_code() == "XMinioConfigError" { 404 } else { 500 };
        return Err(BackendError { status, message: DEFAULT_MESSAGE.into(), detail: r.error_message() });
    }
    let plain = String::from_utf8_lossy(&app.server.open(who, &r.body)?).into_owned();
    ok_json(&Value::Array(parse_config(&plain)))
}

fn restart_flag(r: &ServerResp) -> bool {
    r.header("x-minio-config-applied").map(|v| v != "true").unwrap_or(false)
}

fn quote(v: &str) -> String {
    if v.contains(' ') || v.contains('"') {
        format!("\"{}\"", v.replace('"', "\\\""))
    } else {
        v.to_string()
    }
}

fn kv_line(name: &str, arn: &str, kvs: &[Value]) -> String {
    let target = if arn.is_empty() { name.to_string() } else { format!("{}:{}", name, arn) };
    let pairs: Vec<String> = kvs
        .iter()
        .filter(|kv| !text(kv, "key").is_empty())
        .map(|kv| format!("{}={}", text(kv, "key"), quote(&text(kv, "value"))))
        .collect();
    format!("{} {}", target, pairs.join(" "))
}

/// set answers `PUT /configs/{name}`.
pub async fn set(app: &ConsoleApp, who: &Identity, name: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let Some(kvs) = v.get("key_values").and_then(Value::as_array) else {
        return Ok(missing("key_values", "body"));
    };
    if kvs.is_empty() {
        return Ok(super::go_api::coded(422, 612, "key_values in body should have at least 1 items"));
    }
    let sealed = app.server.seal(who, kv_line(name, &text(&v, "arn_resource_id"), kvs).as_bytes())?;
    let r = require_ok(app.server.send(who, ServerReq::admin("PUT", "/set-config-kv").body(sealed)).await?)?;
    ok_json(&compact(json!({ "restart": restart_flag(&r) })))
}

/// reset answers `POST /configs/{name}/reset`.
pub async fn reset(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    let sealed = app.server.seal(who, name.as_bytes())?;
    let r = require_ok(app.server.send(who, ServerReq::admin("DELETE", "/del-config-kv").body(sealed)).await?)?;
    ok_json(&compact(json!({ "restart": restart_flag(&r) })))
}

/// export answers `GET /configs/export`: the whole configuration as base64 text.
pub async fn export(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let plain = sealed_get(app, who, ServerReq::admin("GET", "/config")).await?;
    let value = base64::engine::general_purpose::STANDARD.encode(plain.as_bytes());
    ok_json(&json!({ "status": "success", "value": value }))
}

/// import answers `POST /configs/import`: the uploaded file replaces the server configuration.
pub async fn import(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let ctype = call.headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let boundary = super::multipart::boundary(&ctype)
        .ok_or_else(|| BackendError::bad_request("expected a multipart/form-data body"))?;
    let body = call.read_body(super::go_api::BODY_LIMIT * 8).await?;
    let part = super::multipart::first_part(&body, &boundary)?;
    let sealed = app.server.seal(who, &part.data)?;
    require_ok(app.server.send(who, ServerReq::admin("PUT", "/config").body(sealed)).await?)?;
    Ok(super::bucket_cfg_api::empty_json())
}

/// restart answers `POST /service/restart` (204).
pub async fn restart(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let req = ServerReq::admin("POST", "/service").q("action", "restart").q("type", "2");
    require_ok(app.server.send(who, req).await?)?;
    Ok(http::empty(204))
}

// ---- nodes, ARNs, notification endpoints -----------------------------------------------------------------

/// nodes answers `GET /nodes`: the endpoints of the servers.
pub async fn nodes(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let info = match admin_info(app, who).await {
        Ok(i) => i,
        Err(e) if e.status == 403 => return ok_json(&json!([])),
        Err(e) => return Err(e),
    };
    let names: Vec<Value> = info
        .get("servers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("endpoint").cloned())
        .collect();
    ok_json(&Value::Array(names))
}

/// arns answers `GET /admin/arns`.
pub async fn arns(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let info = admin_info(app, who).await?;
    let arns: Vec<Value> = info.get("sqsARN").and_then(Value::as_array).cloned().unwrap_or_default();
    ok_json(&json!({ "arns": arr(arns) }))
}

fn entries<'a>(v: &'a Value) -> impl Iterator<Item = (&'a String, &'a Value)> {
    v.as_object().into_iter().flatten()
}

fn endpoint_items(info: &Value) -> Vec<Value> {
    let groups = info.pointer("/services/notifications").and_then(Value::as_array).into_iter().flatten();
    let services = groups.flat_map(entries);
    let targets = services.flat_map(|(service, list)| list.as_array().into_iter().flatten().map(move |t| (service, t)));
    targets
        .flat_map(|(service, t)| entries(t).map(move |(account, st)| (service, account, st)))
        .map(|(service, account, st)| json!({ "service": service, "account_id": account, "status": text(st, "status") }))
        .collect()
}

/// endpoints answers `GET /admin/notification_endpoints`.
pub async fn endpoints(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let info = admin_info(app, who).await?;
    ok_json(&json!({ "notification_endpoints": arr(endpoint_items(&info)) }))
}

/// add_endpoint answers `POST /admin/notification_endpoints` (201).
pub async fn add_endpoint(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let (service, account) = (text(&v, "service"), text(&v, "account_id"));
    if service.is_empty() || account.is_empty() {
        return Ok(missing(if service.is_empty() { "service" } else { "account_id" }, "body"));
    }
    let props = v.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
    let kvs: Vec<Value> = props.iter().map(|(k, val)| json!({ "key": k, "value": val })).collect();
    let line = kv_line(&format!("notify_{}", service), &account, &kvs);
    let sealed = app.server.seal(who, line.as_bytes())?;
    let r = require_ok(app.server.send(who, ServerReq::admin("PUT", "/set-config-kv").body(sealed)).await?)?;
    let out = json!({ "service": service, "account_id": account, "properties": props, "restart": restart_flag(&r) });
    Ok(http::json(201, &compact(out)))
}

/// is_flag keeps `flag` referenced for bool request fields shared with sibling handlers.
pub fn is_flag(v: &Value, k: &str) -> bool {
    flag(v, k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_quoted_values() {
        let kv = split_kv(r#"endpoint="http://x y/" queue_limit=10 flag"#);
        assert_eq!(kv[0], ("endpoint".to_string(), "http://x y/".to_string()));
        assert_eq!(kv[1], ("queue_limit".to_string(), "10".to_string()));
        assert_eq!(kv[2], ("flag".to_string(), String::new()));
    }

    #[test]
    fn parses_targets_and_env_overrides() {
        let text = "# S3LITE_API_REQUESTS_MAX=50\napi requests_max=0 cluster_deadline=10s\nnotify_webhook:x1 endpoint=http://h/\n";
        let cfg = parse_config(text);
        assert_eq!(cfg.len(), 2);
        assert_eq!(cfg[0]["name"], "api");
        assert_eq!(cfg[0]["key_values"][0]["env_override"]["value"], "50");
        assert_eq!(cfg[1]["name"], "notify_webhook:x1");
    }

    #[test]
    fn kv_line_quotes_values_with_spaces() {
        let kvs = vec![json!({"key": "a", "value": "b c"}), json!({"key": "d", "value": "e"})];
        assert_eq!(kv_line("sub", "t1", &kvs), "sub:t1 a=\"b c\" d=e");
    }
}
