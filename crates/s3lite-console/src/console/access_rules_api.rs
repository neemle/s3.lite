//! Bucket access rules (anonymous prefix access in the bucket policy) and the IAM policies / users that reach a bucket.
use super::authz::require_any;
use super::backend::BackendResult;
use super::bucket_cfg_api::{bucket_policy, sub_put};
use super::go_api::{arr, body_json, compact, missing, ok_json, text};
use super::http::{self, ApiResult};
use super::iam_port::{Identity, PolicyEntry};
use super::policy_rules::{rules, set_rule};
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq};
use serde_json::{json, Value};

/// list answers `GET /bucket/{bucket}/access-rules`.
pub async fn list(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    let policy = bucket_policy(app, who, bucket).await?;
    let items: Vec<Value> =
        rules(&policy, bucket).into_iter().map(|(p, a)| compact(json!({ "prefix": p, "access": a }))).collect();
    ok_json(&json!({ "accessRules": arr(items) }))
}

async fn apply(app: &ConsoleApp, who: &Identity, bucket: &str, prefix: &str, access: &str) -> BackendResult<()> {
    let current = bucket_policy(app, who, bucket).await?;
    let next = set_rule(&current, bucket, prefix, access);
    let doc: Value = serde_json::from_str(&next).unwrap_or(Value::Null);
    if doc.get("Statement") == Some(&json!([])) {
        require_ok(app.server.send(who, ServerReq::s3("DELETE", bucket).q("policy", "")).await?)?;
        return Ok(());
    }
    sub_put(app, who, bucket, "policy", next).await
}

/// set answers `PUT /bucket/{bucket}/access-rules`.
pub async fn set(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "prefixAccess").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let access = text(&v, "access");
    if access.is_empty() {
        return Ok(missing("access", "body"));
    }
    apply(app, who, bucket, &text(&v, "prefix"), &access).await?;
    ok_json(&json!(true))
}

/// remove answers `DELETE /bucket/{bucket}/access-rules`.
pub async fn remove(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "prefix").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    apply(app, who, bucket, &text(&v, "prefix"), "none").await?;
    ok_json(&json!(true))
}

fn glob(pattern: &str, s: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), s.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn resources(st: &Value) -> Vec<String> {
    match st.get("Resource") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        _ => Vec::new(),
    }
}

/// reaches tells whether a policy document has a statement with a resource that matches the bucket.
fn reaches(document: &str, bucket: &str) -> bool {
    let doc: Value = serde_json::from_str(document).unwrap_or(Value::Null);
    let targets = [format!("arn:aws:s3:::{}", bucket), format!("arn:aws:s3:::{}/x", bucket)];
    let statements = match doc.get("Statement") {
        Some(Value::Array(a)) => a.clone(),
        Some(v) => vec![v.clone()],
        None => Vec::new(),
    };
    statements.iter().any(|st| resources(st).iter().any(|r| targets.iter().any(|t| glob(r, t))))
}

async fn matching(app: &ConsoleApp, bucket: &str) -> BackendResult<Vec<PolicyEntry>> {
    Ok(app.iam.list_policies().await?.into_iter().filter(|p| reaches(&p.document, bucket)).collect())
}

/// policies answers `GET /bucket-policy/{bucket}`: the IAM policies that reach the bucket.
pub async fn policies(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    require_any(app, who, &["admin:ListUserPolicies", "admin:GetPolicy"]).await?;
    let items = super::policies_api::policy_rows(app, matching(app, bucket).await?).await?;
    let total = items.len();
    Ok(http::json(200, &compact(json!({ "policies": arr(items), "total": total }))))
}

/// users answers `GET /bucket-users/{bucket}`: the users that hold a policy reaching the bucket.
pub async fn users(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    require_any(app, who, &["admin:ListUsers", "admin:GetPolicy"]).await?;
    let mut names = std::collections::BTreeSet::new();
    for p in matching(app, bucket).await? {
        names.extend(app.iam.policy_users(&p.name).await?);
    }
    Ok(http::json(200, &json!(names)))
}
