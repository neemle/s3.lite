//! JSON helpers of the IAM endpoints: request field access and the swagger shapes of users, groups,
//! policies and service accounts.
use super::backend::BackendError;
use super::iam_port::{GroupEntry, PolicyEntry, SvcAccountEntry, UserEntry};
use serde_json::{json, Value};

/// BODY_LIMIT bounds the JSON bodies of the IAM endpoints.
pub const BODY_LIMIT: usize = 1 << 20;

/// text reads a string field ("" when absent).
pub fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// required reads a non-empty string field.
pub fn required(v: &Value, key: &str) -> Result<String, BackendError> {
    match text(v, key) {
        t if t.trim().is_empty() => Err(BackendError::bad_request(format!("{} is required", key))),
        t => Ok(t),
    }
}

/// strings reads a JSON array of strings (a missing field is an empty list).
pub fn strings(v: &Value, key: &str) -> Result<Vec<String>, BackendError> {
    list_of(v.get(key).unwrap_or(&Value::Null), key)
}

/// list_of converts a JSON array of strings (null = empty).
pub fn list_of(v: &Value, what: &str) -> Result<Vec<String>, BackendError> {
    match v {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .iter()
            .map(|i| {
                i.as_str()
                    .map(String::from)
                    .ok_or_else(|| BackendError::bad_request(format!("{} must be a list of strings", what)))
            })
            .collect(),
        _ => Err(BackendError::bad_request(format!("{} must be a list of strings", what))),
    }
}

pub fn user_json(u: &UserEntry) -> Value {
    json!({
        "accessKey": u.access_key,
        "memberOf": if u.groups.is_empty() { Value::Null } else { json!(u.groups) },
        "policy": u.policies,
        "status": u.status,
        "hasPolicy": !u.policies.is_empty(),
    })
}

/// user_row is the user model of the list endpoint (no `hasPolicy`).
pub fn user_row(u: &UserEntry) -> Value {
    let mut v = user_json(u);
    if let Some(m) = v.as_object_mut() {
        m.remove("hasPolicy");
    }
    v
}

pub fn group_json(g: &GroupEntry) -> Value {
    json!({ "name": g.name, "members": g.members, "policy": g.policies.join(","), "status": g.status })
}

/// BUILTIN_POLICIES are the canned policies every server ships with.
const BUILTIN_POLICIES: [&str; 11] = [
    "readonly", "writeonly", "readwrite", "diagnostics", "consoleAdmin", "consolereadonly", "tablesAdmin",
    "tablesReadWrite", "tablesReadOnly", "iamAdmin", "infraAdmin",
];

/// policy_json is the policy model: name, document and the built-in flag.
pub fn policy_json(p: &PolicyEntry) -> Value {
    let builtin = BUILTIN_POLICIES.contains(&p.name.as_str());
    let mut v = json!({ "name": p.name, "policy": p.document });
    if builtin {
        v["builtin"] = json!(true);
        v["modified"] = json!(false);
    }
    v
}

/// policy_row is policy_json plus the number of users and groups that hold the policy (list models).
pub fn policy_row(p: &PolicyEntry, users: usize, groups: usize) -> Value {
    let mut v = policy_json(p);
    v["userCount"] = json!(users);
    v["groupCount"] = json!(groups);
    v
}

/// svc_row is an item of the service account list.
pub fn svc_row(a: &SvcAccountEntry) -> Value {
    json!({
        "accessKey": a.access_key,
        "name": a.name,
        "description": a.description,
        "expiration": a.expiration,
        "accountStatus": a.status,
    })
}

/// svc_json is the detail of one service account.
pub fn svc_json(a: &SvcAccountEntry) -> Value {
    json!({
        "parentUser": a.parent,
        "accountStatus": a.status,
        "name": a.name,
        "description": a.description,
        "policy": a.policy,
        "impliedPolicy": a.implied_policy,
        "expiration": a.expiration,
    })
}
