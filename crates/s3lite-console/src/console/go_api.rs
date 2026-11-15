//! Response conventions of the Go console (go-swagger models and error bodies) shared by the REST handlers.
use super::backend::{BackendError, BackendResult};
use super::http::{self, Resp};
use super::router::Call;
use serde_json::{json, Map, Value};

/// BODY_LIMIT bounds the JSON bodies of the console endpoints.
pub const BODY_LIMIT: usize = 1 << 20;

/// coded renders the go-swagger validation/parse error body `{"code":..,"message":..}`.
pub fn coded(status: u16, code: u32, message: &str) -> Resp {
    http::json(status, &json!({ "code": code, "message": message }))
}

/// missing is the 422 error of a required request field that is absent.
pub fn missing(field: &str, place: &str) -> Resp {
    coded(422, 602, &format!("{} in {} is required", field, place))
}

/// bad_body is the 400 error of an unparsable JSON body.
pub fn bad_body(what: &str, err: &str) -> Resp {
    coded(400, 400, &format!("parsing {} body from \"\" failed, because {}", what, err))
}

/// compact drops the zero values (empty strings, 0, false) of an object like Go omitempty; null (a nil Go
/// slice built with `arr`) stays.
pub fn compact(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(_, v)| !matches!(v, Value::Bool(false)) && v != &json!("") && v != &json!(0))
                .collect::<Map<String, Value>>(),
        ),
        other => other,
    }
}

/// arr renders a list like a nil-able Go slice: `null` when empty.
pub fn arr(items: Vec<Value>) -> Value {
    if items.is_empty() {
        Value::Null
    } else {
        Value::Array(items)
    }
}

/// body_json reads and parses the JSON request body; a parse failure is the Go 400 error.
pub async fn body_json(call: &mut Call, what: &str) -> Result<Value, Resp> {
    let ctype = call.headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let has_body = call.headers.get("content-length").and_then(|v| v.to_str().ok()).map(|n| n != "0").unwrap_or(false);
    if has_body && !ctype.to_ascii_lowercase().starts_with("application/json") {
        let shown = if ctype.is_empty() { "application/octet-stream" } else { ctype.as_str() };
        return Err(coded(415, 415, &format!("unsupported media type \"{}\", only [application/json] are allowed", shown)));
    }
    let raw = call.read_body(BODY_LIMIT).await.map_err(|e| http::api_error(&e))?;
    serde_json::from_slice(&raw).map_err(|e| bad_body(what, &e.to_string()))
}

/// text reads a string field ("" when absent).
pub fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// flag reads a boolean field (false when absent).
pub fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// unmatched answers a request no handler took: the go-swagger 404 / 405, or 501 for a known operation that is not
/// implemented here.
pub fn unmatched(method: &str, segs: &[&str]) -> Resp {
    use super::route_table::{lookup, Lookup};
    let path = format!("/api/v1/{}", segs.join("/"));
    match lookup(method, segs) {
        Lookup::NoPath => coded(404, 404, &format!("path {} was not found", path)),
        Lookup::WrongMethod(allowed) => {
            coded(405, 405, &format!("method {} is not allowed, but [{}] are", method, allowed.join(" ")))
        }
        Lookup::Known => http::not_implemented(&format!("{} {}", method, segs.join("/"))),
    }
}

/// ok_json is a 200 JSON response.
pub fn ok_json(v: &Value) -> BackendResult<Resp> {
    Ok(http::json(200, v))
}

/// failed renders a backend error as the Go `ApiError`.
pub fn failed(e: BackendError) -> Resp {
    http::api_error(&e)
}

/// version_id reads the `version_id` query (the console also sends `versionID`).
pub fn version_id(call: &Call) -> String {
    match call.q("version_id") {
        v if !v.is_empty() => v,
        _ => call.q("versionID"),
    }
}
