//! Group endpoints: `/groups`, `/group/{name}`.
use super::authz::{require_admin, require_any};
use super::backend::BackendError;
use super::http::{self, ApiResult};
use super::iam_json::{group_json, required, strings, text, BODY_LIMIT};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use serde_json::json;

/// list answers `GET /groups`.
pub async fn list(app: &ConsoleApp, who: &Identity) -> ApiResult {
    require_admin(app, who, "admin:ListGroups").await?;
    let groups = app.iam.list_groups().await?;
    Ok(http::json(200, &super::go_api::compact(json!({ "groups": groups, "total": groups.len() }))))
}

/// add answers `POST /groups` (201).
pub async fn add(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let (name, members) = (required(&v, "group")?, strings(&v, "members")?);
    require_admin(app, who, "admin:AddUserToGroup").await?;
    app.iam.add_group(&name, &members).await?;
    Ok(http::empty(201))
}

/// info answers `GET /group/{name}`.
pub async fn info(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_any(app, who, &["admin:GetGroup", "admin:ListGroups"]).await?;
    Ok(http::json(200, &group_json(&app.iam.get_group(name).await?)))
}

async fn apply_members(app: &ConsoleApp, who: &Identity, name: &str, want: &[String]) -> Result<(), BackendError> {
    let have = app.iam.get_group(name).await?.members;
    let added = want.iter().any(|m| !have.contains(m));
    let removed = have.iter().any(|m| !want.contains(m));
    if added {
        require_admin(app, who, "admin:AddUserToGroup").await?;
    }
    if removed {
        require_admin(app, who, "admin:RemoveUserFromGroup").await?;
    }
    if added || removed {
        app.iam.set_group_members(name, want).await?;
    }
    Ok(())
}

async fn apply_status(app: &ConsoleApp, who: &Identity, name: &str, status: &str) -> Result<(), BackendError> {
    let enabled = match status {
        "" => return Ok(()),
        "enabled" => true,
        "disabled" => false,
        _ => return Err(BackendError::bad_request("status must be enabled or disabled")),
    };
    if app.iam.get_group(name).await?.status == status {
        return Ok(());
    }
    require_admin(app, who, if enabled { "admin:EnableGroup" } else { "admin:DisableGroup" }).await?;
    app.iam.set_group_status(name, enabled).await
}

/// update answers `PUT /group/{name}` (members and status).
pub async fn update(app: &ConsoleApp, who: &Identity, name: &str, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let members = strings(&v, "members")?;
    apply_members(app, who, name, &members).await?;
    apply_status(app, who, name, &text(&v, "status")).await?;
    Ok(http::json(200, &group_json(&app.iam.get_group(name).await?)))
}

/// remove answers `DELETE /group/{name}` (204).
pub async fn remove(app: &ConsoleApp, who: &Identity, name: &str) -> ApiResult {
    require_admin(app, who, "admin:RemoveUserFromGroup").await?;
    app.iam.remove_group(name).await?;
    Ok(http::empty(204))
}
