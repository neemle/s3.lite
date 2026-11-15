//! Policy endpoints: `/policies`, `/policy/{name}`, `/policies/{policy}/users|groups`, `/set-policy[-multi]`.
use super::authz::{require_admin, require_any};
use super::backend::BackendError;
use super::http::{self, ApiResult};
use super::iam_json::{policy_json, required, strings, text, BODY_LIMIT};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::DEFAULT_MESSAGE;
use serde_json::{json, Value};

/// policy_rows renders policies with their user and group counts.
pub async fn policy_rows(app: &ConsoleApp, policies: Vec<super::iam_port::PolicyEntry>) -> Result<Vec<Value>, BackendError> {
    let mut rows = Vec::with_capacity(policies.len());
    for p in &policies {
        let (users, groups) = (app.iam.policy_users(&p.name).await?.len(), app.iam.policy_groups(&p.name).await?.len());
        rows.push(super::iam_json::policy_row(p, users, groups));
    }
    Ok(rows)
}

/// list answers `GET /policies`.
pub async fn list(app: &ConsoleApp, who: &Identity) -> ApiResult {
    require_any(app, who, &["admin:ListUserPolicies", "admin:GetPolicy"]).await?;
    let items = policy_rows(app, app.iam.list_policies().await?).await?;
    Ok(http::json(200, &json!({ "policies": items, "total": items.len() })))
}

/// add answers `POST /policies` (201).
pub async fn add(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let (name, document) = (required(&v, "name")?, required(&v, "policy")?);
    require_admin(app, who, "admin:CreatePolicy").await?;
    let created = app.iam.add_policy(&name, &document).await?;
    Ok(http::json(201, &policy_json(&created)))
}

/// info answers `GET /policy/{name}`.
pub async fn info(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_admin(app, who, "admin:GetPolicy").await?;
    let policy = app.iam.get_policy(name).await.map_err(|e| BackendError { status: 500, message: DEFAULT_MESSAGE.into(), detail: e.message })?;
    Ok(http::json(200, &policy_json(&policy)))
}

/// remove answers `DELETE /policy/{name}` (204).
pub async fn remove(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_admin(app, who, "admin:DeletePolicy").await?;
    app.iam.remove_policy(name).await?;
    Ok(http::empty(204))
}

/// users answers `GET /policies/{policy}/users`.
pub async fn users(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_any(app, who, &["admin:ListUsers", "admin:GetPolicy"]).await?;
    Ok(http::json(200, &json!(app.iam.policy_users(name).await?)))
}

/// groups answers `GET /policies/{policy}/groups`.
pub async fn groups(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_any(app, who, &["admin:ListGroups", "admin:GetPolicy"]).await?;
    Ok(http::json(200, &json!(app.iam.policy_groups(name).await?)))
}

fn entity_kind(v: &Value) -> Result<bool, BackendError> {
    match text(v, "entityType").as_str() {
        "user" => Ok(false),
        "group" => Ok(true),
        _ => Err(BackendError::bad_request("entityType must be user or group")),
    }
}

/// set answers `PUT /set-policy`: the entity ends up with exactly these policies (204).
pub async fn set(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let (name, is_group) = (required(&v, "entityName")?, entity_kind(&v)?);
    let policies = strings(&v, "name")?;
    require_admin(app, who, "admin:AttachUserOrGroupPolicy").await?;
    app.iam.set_policies(&name, is_group, &policies).await?;
    Ok(http::empty(204))
}

/// set_multi answers `PUT /set-policy-multi`: the policies are set on every user and group (204).
pub async fn set_multi(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let (policies, users, groups) = (strings(&v, "name")?, strings(&v, "users")?, strings(&v, "groups")?);
    require_admin(app, who, "admin:AttachUserOrGroupPolicy").await?;
    for user in &users {
        app.iam.set_policies(user, false, &policies).await?;
    }
    for group in &groups {
        app.iam.set_policies(group, true, &policies).await?;
    }
    Ok(http::empty(204))
}
