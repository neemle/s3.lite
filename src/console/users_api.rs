//! User endpoints: `/users`, `/user/{name}`, `/user/{name}/groups`, `/user/policy`, bulk group updates.
use super::authz::{require, require_admin, require_any};
use super::backend::BackendError;
use super::http::{self, ApiResult};
use super::iam_json::{list_of, required, strings, text, user_json, user_row, BODY_LIMIT};
use super::iam_port::{Access, Identity, NewUser, UserEntry};
use super::router::{Call, ConsoleApp};
use serde_json::{json, Value};

/// list answers `GET /users`.
pub async fn list(app: &ConsoleApp, who: &Identity) -> ApiResult {
    require_admin(app, who, "admin:ListUsers").await?;
    let users: Vec<Value> = app.iam.list_users().await?.iter().map(user_row).collect();
    Ok(http::json(200, &json!({ "users": users })))
}

/// add answers `POST /users`.
pub async fn add(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let req = NewUser {
        access_key: required(&v, "accessKey")?,
        secret_key: required(&v, "secretKey")?,
        groups: strings(&v, "groups")?,
        policies: strings(&v, "policies")?,
    };
    require_admin(app, who, "admin:CreateUser").await?;
    if !req.groups.is_empty() {
        require_admin(app, who, "admin:AddUserToGroup").await?;
    }
    if !req.policies.is_empty() {
        require_admin(app, who, "admin:AttachUserOrGroupPolicy").await?;
    }
    let user = app.iam.add_user(&req).await?;
    Ok(http::json(201, &user_json(&user)))
}

/// missing_user is the Go console reply for an unknown user.
fn missing_user(e: BackendError) -> BackendError {
    if e.status == 404 {
        return BackendError { status: 404, message: "User doesn't exist".into(), detail: e.message };
    }
    e
}

/// info answers `GET /user/{name}`.
pub async fn info(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    if name == who.access_key {
        require(app, who, &Access::own("admin:GetUser")).await?;
    } else {
        require_any(app, who, &["admin:GetUser", "admin:ListUsers"]).await?;
    }
    let user = app.iam.get_user(name).await.map_err(missing_user)?;
    Ok(http::json(200, &user_json(&user)))
}

fn group_changes(have: &[String], want: &[String]) -> (bool, bool) {
    (want.iter().any(|g| !have.contains(g)), have.iter().any(|g| !want.contains(g)))
}

/// apply_groups replaces the group memberships of a user after checking the group permissions.
async fn apply_groups(app: &ConsoleApp, who: &Identity, user: &UserEntry, want: &[String]) -> Result<(), BackendError> {
    let (added, removed) = group_changes(&user.groups, want);
    if added {
        require_admin(app, who, "admin:AddUserToGroup").await?;
    }
    if removed {
        require_admin(app, who, "admin:RemoveUserFromGroup").await?;
    }
    if added || removed {
        app.iam.set_user_groups(&user.access_key, want).await?;
    }
    Ok(())
}

/// apply_status enables or disables the user when the requested status differs.
async fn apply_status(app: &ConsoleApp, who: &Identity, user: &UserEntry, status: &str) -> Result<(), BackendError> {
    let enabled = match status {
        "enabled" => true,
        "disabled" => false,
        _ => return Err(BackendError::bad_request("status must be enabled or disabled")),
    };
    if user.status == status {
        return Ok(());
    }
    require_admin(app, who, if enabled { "admin:EnableUser" } else { "admin:DisableUser" }).await?;
    app.iam.set_user_status(&user.access_key, enabled).await
}

/// update answers `PUT /user/{name}` (status and group memberships).
pub async fn update(app: &ConsoleApp, who: &Identity, name: &str, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let groups = strings(&v, "groups")?;
    let user = app.iam.get_user(name).await?;
    apply_status(app, who, &user, &text(&v, "status")).await?;
    apply_groups(app, who, &user, &groups).await?;
    Ok(http::json(200, &user_json(&app.iam.get_user(name).await?)))
}

/// set_groups answers `PUT /user/{name}/groups`.
pub async fn set_groups(app: &ConsoleApp, who: &Identity, name: &str, call: &mut Call) -> ApiResult {
    let groups = strings(&call.json_body(BODY_LIMIT).await?, "groups")?;
    let user = app.iam.get_user(name).await?;
    apply_groups(app, who, &user, &groups).await?;
    Ok(http::json(200, &user_json(&app.iam.get_user(name).await?)))
}

/// remove answers `DELETE /user/{name}` (204).
pub async fn remove(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_admin(app, who, "admin:DeleteUser").await?;
    if name == who.access_key {
        return Err(BackendError::new(403, "you cannot remove the user you are logged in as"));
    }
    app.iam.remove_user(name).await?;
    Ok(http::empty(204))
}

/// bulk_groups answers `PUT /users-groups-bulk`: every user joins every group.
pub async fn bulk_groups(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let (users, groups) = (strings(&v, "users")?, strings(&v, "groups")?);
    require_admin(app, who, "admin:AddUserToGroup").await?;
    for group in &groups {
        app.iam.add_group(group, &users).await?;
    }
    Ok(http::empty(200))
}

/// user_policy answers `GET /user/policy`: the effective policy of the logged-in user, as a JSON string.
pub async fn user_policy(app: &ConsoleApp, who: &Identity) -> ApiResult {
    let doc = app.iam.effective_policy(who).await?;
    Ok(http::json(200, &Value::String(doc)))
}

/// policies_of answers `GET /user/{name}/policies`.
pub async fn policies_of(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_any(app, who, &["admin:ListUserPolicies", "admin:GetUser"]).await?;
    let doc = app.iam.user_policy(name).await?;
    Ok(http::json(200, &json!({ "policy": doc })))
}

/// service_account_counts answers `POST /users/service-accounts`.
pub async fn service_account_counts(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let names = list_of(&call.json_body(BODY_LIMIT).await?, "users")?;
    require_admin(app, who, "admin:ListServiceAccounts").await?;
    let mut rows = Vec::new();
    for name in names {
        let count = app.iam.list_service_accounts(&name).await?.len();
        rows.push(json!({ "userName": name, "numSAs": count }));
    }
    let has = rows.iter().any(|r| r["numSAs"].as_u64().unwrap_or(0) > 0);
    Ok(http::json(200, &json!({ "hasSA": has, "userServiceAccountList": rows })))
}
