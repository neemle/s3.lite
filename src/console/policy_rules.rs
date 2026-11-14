//! Prefix access rules of a bucket policy (S3 client `policy.GetPolicies` / `SetPolicy`): `readonly`, `writeonly`
//! and `readwrite` access of anonymous users to the objects below a prefix.
use serde_json::{json, Map, Value};

const READ_BUCKET: [&str; 1] = ["s3:GetBucketLocation"];
const LIST_BUCKET: [&str; 1] = ["s3:ListBucket"];
const WRITE_BUCKET: [&str; 1] = ["s3:ListBucketMultipartUploads"];
const READ_OBJECT: [&str; 1] = ["s3:GetObject"];
const WRITE_OBJECT: [&str; 4] = ["s3:AbortMultipartUpload", "s3:DeleteObject", "s3:ListMultipartUploadParts", "s3:PutObject"];

fn statement(actions: &[&str], resource: String, cond_prefix: Option<&str>) -> Value {
    let mut s = json!({ "Action": actions, "Effect": "Allow", "Principal": { "AWS": ["*"] }, "Resource": [resource] });
    if let Some(p) = cond_prefix {
        s["Condition"] = json!({ "StringEquals": { "s3:prefix": [p] } });
    }
    s
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        _ => Vec::new(),
    }
}

fn is_public(st: &Value) -> bool {
    let any = |v: &Value| strings(Some(v)).iter().any(|s| s == "*");
    let principal = st.get("Principal").map(|p| any(p) || p.get("AWS").map(any).unwrap_or(false));
    st.get("Effect").and_then(Value::as_str) == Some("Allow") && principal.unwrap_or(false)
}

/// object_prefix returns the prefix of an object-level resource ("" for the whole bucket).
fn object_prefix(resource: &str, bucket: &str) -> Option<String> {
    let rest = resource.strip_prefix(&format!("arn:aws:s3:::{}/", bucket))?;
    Some(rest.strip_suffix('*').unwrap_or(rest).to_string())
}

fn statements(policy: &Value) -> Vec<Value> {
    match policy.get("Statement") {
        Some(Value::Array(a)) => a.clone(),
        Some(v @ Value::Object(_)) => vec![v.clone()],
        _ => Vec::new(),
    }
}

fn access_name(actions: &[String]) -> Option<&'static str> {
    let has = |a: &str| actions.iter().any(|x| x == a || x == "s3:*");
    match (has("s3:GetObject"), has("s3:PutObject")) {
        (true, true) => Some("readwrite"),
        (true, false) => Some("readonly"),
        (false, true) => Some("writeonly"),
        _ => None,
    }
}

/// rules lists (prefix, access) of the public object-level statements of the policy.
pub fn rules(policy: &str, bucket: &str) -> Vec<(String, String)> {
    let doc: Value = serde_json::from_str(policy).unwrap_or(Value::Null);
    let mut by_prefix: Vec<(String, Vec<String>)> = Vec::new();
    for st in statements(&doc).iter().filter(|s| is_public(s)) {
        let actions = strings(st.get("Action"));
        for p in strings(st.get("Resource")).iter().filter_map(|r| object_prefix(r, bucket)) {
            match by_prefix.iter_mut().find(|(k, _)| k == &p) {
                Some((_, a)) => a.extend(actions.clone()),
                None => by_prefix.push((p, actions.clone())),
            }
        }
    }
    by_prefix.into_iter().filter_map(|(p, a)| access_name(&a).map(|n| (p, n.to_string()))).collect()
}

fn touches(st: &Value, bucket: &str, prefix: &str) -> bool {
    let obj = format!("arn:aws:s3:::{}/{}*", bucket, prefix);
    let list_cond = st.pointer("/Condition/StringEquals/s3:prefix").map(|v| strings(Some(v)));
    strings(st.get("Resource")).iter().any(|r| r == &obj) || list_cond == Some(vec![prefix.to_string()])
}

fn bucket_level(bucket: &str, access: &str, prefix: &str) -> Vec<Value> {
    let arn = format!("arn:aws:s3:::{}", bucket);
    let mut base: Vec<&str> = READ_BUCKET.to_vec();
    if matches!(access, "writeonly" | "readwrite") {
        base.extend(WRITE_BUCKET);
    }
    let mut out = vec![statement(&base, arn.clone(), None)];
    if matches!(access, "readonly" | "readwrite") {
        out.push(statement(&LIST_BUCKET, arn, if prefix.is_empty() { None } else { Some(prefix) }));
    }
    out
}

fn object_level(bucket: &str, access: &str, prefix: &str) -> Value {
    let mut acts: Vec<&str> = Vec::new();
    if matches!(access, "readonly" | "readwrite") {
        acts.extend(READ_OBJECT);
    }
    if matches!(access, "writeonly" | "readwrite") {
        acts.extend(WRITE_OBJECT);
    }
    acts.sort();
    statement(&acts, format!("arn:aws:s3:::{}/{}*", bucket, prefix), None)
}

/// set_rule returns the policy with the prefix rule replaced (`none` removes it).
pub fn set_rule(policy: &str, bucket: &str, prefix: &str, access: &str) -> String {
    let doc: Value = serde_json::from_str(policy).unwrap_or(Value::Null);
    let mut out: Vec<Value> = statements(&doc).into_iter().filter(|s| !touches(s, bucket, prefix)).collect();
    if access != "none" {
        out.extend(bucket_level(bucket, access, prefix));
        out.push(object_level(bucket, access, prefix));
    }
    let mut m = Map::new();
    m.insert("Statement".into(), Value::Array(out));
    m.insert("Version".into(), json!("2012-10-17"));
    Value::Object(m).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_then_read_back() {
        let p = set_rule("", "bk", "p/", "readonly");
        assert_eq!(rules(&p, "bk"), vec![("p/".to_string(), "readonly".to_string())]);
        let p = set_rule(&p, "bk", "q/", "readwrite");
        assert_eq!(rules(&p, "bk")[1].0, "q/");
        let p = set_rule(&p, "bk", "p/", "none");
        assert_eq!(rules(&p, "bk"), vec![("q/".to_string(), "readwrite".to_string())]);
    }

    #[test]
    fn whole_bucket_prefix_is_empty() {
        let p = set_rule("", "bk", "", "writeonly");
        assert_eq!(rules(&p, "bk"), vec![(String::new(), "writeonly".to_string())]);
    }
}
