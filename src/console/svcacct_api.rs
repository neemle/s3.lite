//! Service account (access key) endpoints: `/service-accounts[...]`, `/service-account-credentials` and the
//! per-user variants below `/user/{name}`.
use super::authz::require;
use super::backend::BackendError;
use super::http::{self, ApiResult};
use super::iam_json::{list_of, svc_json, svc_row, text, BODY_LIMIT};
use super::iam_port::{Access, Identity, NewSvcAccount, SvcAccountUpdate};
use super::router::{Call, ConsoleApp};
use serde_json::{json, Value};

/// authorize checks the action on the service accounts of `parent`: one's own accounts only need the action
/// not to be denied, other users' accounts need it allowed, and only the root user manages the root's.
async fn authorize(app: &ConsoleApp, who: &Identity, parent: &str, action: &str) -> Result<(), BackendError> {
    if parent == app.iam.root_access_key() && !who.owner {
        return Err(BackendError::new(403, "Access Denied."));
    }
    let access = if parent == who.access_key {
        Access::own(action)
    } else {
        Access::admin(action)
    };
    require(app, who, &access).await
}

/// list answers `GET /service-accounts` and `GET /user/{name}/service-accounts`.
pub async fn list(app: &ConsoleApp, who: &Identity, parent: Option<&str>) -> ApiResult {
    let parent = parent.unwrap_or(who.access_key.as_str());
    authorize(app, who, parent, "admin:ListServiceAccounts").await?;
    let rows: Vec<Value> = app
        .iam
        .list_service_accounts(parent)
        .await?
        .iter()
        .map(svc_row)
        .collect();
    Ok(http::json(200, &Value::Array(rows)))
}

fn creation_request(parent: &str, v: &Value, with_keys: bool) -> NewSvcAccount {
    let description = match text(v, "description") {
        d if d.is_empty() => text(v, "comment"),
        d => d,
    };
    let (access_key, secret_key) = if with_keys {
        (text(v, "accessKey"), text(v, "secretKey"))
    } else {
        Default::default()
    };
    NewSvcAccount {
        parent: parent.to_string(),
        access_key,
        secret_key,
        name: text(v, "name"),
        description,
        expiry: text(v, "expiry"),
        policy: text(v, "policy"),
    }
}

/// create answers the four create endpoints (201): for oneself or for `parent`, with generated or given keys.
pub async fn create(
    app: &ConsoleApp,
    who: &Identity,
    call: &mut Call,
    parent: Option<&str>,
    with_keys: bool,
) -> ApiResult {
    let parent = parent.unwrap_or(who.access_key.as_str()).to_string();
    let req = creation_request(&parent, &call.json_body(BODY_LIMIT).await?, with_keys);
    authorize(app, who, &parent, "admin:CreateServiceAccount").await?;
    let creds = app.iam.create_service_account(&req).await?;
    Ok(http::json(
        201,
        &json!({ "accessKey": creds.access_key, "secretKey": creds.secret_key, "url": "" }),
    ))
}

/// get answers `GET /service-accounts/{access_key}`.
pub async fn get(app: &ConsoleApp, who: &Identity, access_key: &str) -> ApiResult {
    let parent = app.iam.service_account_parent(access_key).await?;
    authorize(app, who, &parent, "admin:ListServiceAccounts").await?;
    Ok(http::json(
        200,
        &svc_json(&app.iam.get_service_account(access_key).await?),
    ))
}

fn update_request(v: &Value) -> SvcAccountUpdate {
    SvcAccountUpdate {
        name: text(v, "name"),
        description: text(v, "description"),
        expiry: text(v, "expiry"),
        policy: text(v, "policy"),
        secret_key: text(v, "secretKey"),
        status: text(v, "status"),
    }
}

/// update answers `PUT /service-accounts/{access_key}`.
pub async fn update(app: &ConsoleApp, who: &Identity, access_key: &str, call: &mut Call) -> ApiResult {
    let req = update_request(&call.json_body(BODY_LIMIT).await?);
    let parent = app.iam.service_account_parent(access_key).await?;
    authorize(app, who, &parent, "admin:UpdateServiceAccount").await?;
    app.iam.update_service_account(access_key, &req).await?;
    Ok(http::empty(200))
}

async fn remove_one(app: &ConsoleApp, who: &Identity, access_key: &str) -> Result<(), BackendError> {
    let parent = app.iam.service_account_parent(access_key).await?;
    authorize(app, who, &parent, "admin:RemoveServiceAccount").await?;
    app.iam.delete_service_account(access_key).await
}

/// delete answers `DELETE /service-accounts/{access_key}` (204).
pub async fn delete(app: &ConsoleApp, who: &Identity, access_key: &str) -> ApiResult {
    remove_one(app, who, access_key).await?;
    Ok(http::empty(204))
}

/// delete_many answers `DELETE /service-accounts/delete-multi` (204).
pub async fn delete_many(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let keys = list_of(&call.json_body(BODY_LIMIT).await?, "access keys")?;
    for key in &keys {
        remove_one(app, who, key).await?;
    }
    Ok(http::empty(204))
}
