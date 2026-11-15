//! Account endpoints: password changes (`/account/change-password`, `/account/change-user-password`) and the
//! deployment summary (`/admin/info`).
use super::authz::{require, require_admin};
use super::backend::BackendError;
use super::http::{self, ApiResult};
use super::iam_json::{required, BODY_LIMIT};
use super::iam_port::{Access, Identity};
use super::router::{Call, ConsoleApp};
use serde_json::{json, Value};

/// change_user_password answers `POST /account/change-user-password` (201): an administrator sets the
/// password of a user; changing one's own password only needs the action not to be denied.
pub async fn change_user_password(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let (user, secret) = (required(&v, "selectedUser")?, required(&v, "newSecretKey")?);
    if user == who.access_key {
        require(app, who, &Access::own("admin:ChangeMyPassword")).await?;
    } else {
        require_admin(app, who, "admin:CreateUser").await?;
    }
    app.iam.set_user_secret(&user, &secret).await?;
    Ok(http::empty(201))
}

/// change_password answers `POST /account/change-password` (204): the logged-in user changes its own password.
pub async fn change_password(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = call.json_body(BODY_LIMIT).await?;
    let (current, secret) = (required(&v, "current_secret_key")?, required(&v, "new_secret_key")?);
    if who.owner {
        return Err(BackendError::bad_request("the root credentials are set by the server configuration"));
    }
    require(app, who, &Access::own("admin:ChangeMyPassword")).await?;
    if app.iam.login(&who.access_key, &current).await.is_err() {
        return Err(BackendError::bad_request("the current password is not valid"));
    }
    app.iam.set_user_secret(&who.access_key, &secret).await?;
    Ok(http::empty(204))
}

fn drive_json(d: &super::backend::DriveInfo) -> Value {
    json!({
        "uuid": d.uuid, "state": d.state, "endpoint": d.endpoint, "drivePath": d.path, "rootDisk": false,
        "totalSpace": d.total, "usedSpace": d.used, "availableSpace": d.available, "healing": d.healing,
    })
}

fn server_json(s: &super::backend::ServerInfo) -> Value {
    json!({
        "state": s.state, "endpoint": s.endpoint, "uptime": s.uptime_secs, "version": s.version,
        "commitID": s.commit, "poolNumber": 1, "network": {},
        "drives": s.drives.iter().map(drive_json).collect::<Vec<Value>>(),
    })
}

/// admin_info answers `GET /admin/info`.
pub async fn admin_info(app: &ConsoleApp, who: &Identity) -> ApiResult {
    require_admin(app, who, "admin:ServerInfo").await?;
    let i = app.backend.admin_info().await?;
    Ok(http::json(
        200,
        &json!({
            "buckets": i.buckets, "objects": i.objects, "usage": i.usage,
            "advancedMetricsStatus": "not configured", "widgets": [],
            "backend": {
                "backendType": i.backend_type, "onlineDrives": i.online_drives, "offlineDrives": i.offline_drives,
                "standardSCParity": i.standard_parity, "rrSCParity": i.rr_parity,
            },
            "servers": i.servers.iter().map(server_json).collect::<Vec<Value>>(),
        }),
    ))
}
