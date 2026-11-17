//! Routing of the IAM/admin REST group (users, groups, policies, service accounts, admin info).
use super::http::{self, Resp};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::{account_api, groups_api, policies_api, svcacct_api, users_api};

/// route dispatches an IAM/admin request; `None` when the route does not belong to this group.
pub async fn route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<Resp> {
    if let Some(r) = users_route(app, call, s, who).await {
        return Some(http::done(r));
    }
    if let Some(r) = groups_route(app, call, s, who).await {
        return Some(http::done(r));
    }
    if let Some(r) = policies_route(app, call, s, who).await {
        return Some(http::done(r));
    }
    svc_route(app, call, s, who).await.map(http::done)
}

/// users_route dispatches the user, account and admin info requests.
async fn users_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    if let Some(r) = users_list_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = user_item_route(app, call, s, who).await {
        return Some(r);
    }
    account_route(app, call, s, who).await
}

async fn users_list_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["users"]) => users_api::list(app, who).await,
        ("POST", ["users"]) => users_api::add(app, who, call).await,
        ("POST", ["users", "service-accounts"]) => users_api::service_account_counts(app, who, call).await,
        ("PUT", ["users-groups-bulk"]) => users_api::bulk_groups(app, who, call).await,
        ("GET", ["user", "policy"]) => users_api::user_policy(app, who).await,
        _ => return None,
    })
}

async fn user_item_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["user", name]) => users_api::info(app, who, name).await,
        ("PUT", ["user", name]) => users_api::update(app, who, name, call).await,
        ("DELETE", ["user", name]) => users_api::remove(app, who, name).await,
        ("PUT", ["user", name, "groups"]) => users_api::set_groups(app, who, name, call).await,
        ("GET", ["user", name, "policies"]) => users_api::policies_of(app, who, name).await,
        _ => return None,
    })
}

async fn account_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("POST", ["account", "change-user-password"]) => account_api::change_user_password(app, who, call).await,
        ("POST", ["account", "change-password"]) => account_api::change_password(app, who, call).await,
        ("GET", ["admin", "info"]) => account_api::admin_info(app, who).await,
        _ => return None,
    })
}

async fn groups_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["groups"]) => groups_api::list(app, who).await,
        ("POST", ["groups"]) => groups_api::add(app, who, call).await,
        ("GET", ["group", name]) => groups_api::info(app, who, name).await,
        ("PUT", ["group", name]) => groups_api::update(app, who, name, call).await,
        ("DELETE", ["group", name]) => groups_api::remove(app, who, name).await,
        _ => return None,
    })
}

async fn policies_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["policies"]) => policies_api::list(app, who).await,
        ("POST", ["policies"]) => policies_api::add(app, who, call).await,
        ("GET", ["policies", name, "users"]) => policies_api::users(app, who, name).await,
        ("GET", ["policies", name, "groups"]) => policies_api::groups(app, who, name).await,
        ("GET", ["policy", name]) => policies_api::info(app, who, name).await,
        ("DELETE", ["policy", name]) => policies_api::remove(app, who, name).await,
        ("PUT", ["set-policy"]) => policies_api::set(app, who, call).await,
        ("PUT", ["set-policy-multi"]) => policies_api::set_multi(app, who, call).await,
        _ => return None,
    })
}

/// svc_route dispatches the service account requests.
async fn svc_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    if let Some(r) = svc_own_route(app, call, s, who).await {
        return Some(r);
    }
    svc_of_user_route(app, call, s, who).await
}

async fn svc_own_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["service-accounts"]) => svcacct_api::list(app, who, None).await,
        ("POST", ["service-accounts"]) => svcacct_api::create(app, who, call, None, false).await,
        ("POST", ["service-account-credentials"]) => svcacct_api::create(app, who, call, None, true).await,
        ("DELETE", ["service-accounts", "delete-multi"]) => svcacct_api::delete_many(app, who, call).await,
        ("GET", ["service-accounts", key]) => svcacct_api::get(app, who, key).await,
        ("PUT", ["service-accounts", key]) => svcacct_api::update(app, who, key, call).await,
        ("DELETE", ["service-accounts", key]) => svcacct_api::delete(app, who, key).await,
        _ => return None,
    })
}

async fn svc_of_user_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<http::ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["user", name, "service-accounts"]) => svcacct_api::list(app, who, Some(name)).await,
        ("POST", ["user", name, "service-accounts"]) => svcacct_api::create(app, who, call, Some(name), false).await,
        ("POST", ["user", name, "service-account-credentials"]) => {
            svcacct_api::create(app, who, call, Some(name), true).await
        }
        _ => return None,
    })
}
