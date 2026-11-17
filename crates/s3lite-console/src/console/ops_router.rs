//! Routing of the operations that run through the server API port: bucket settings, events, replication,
//! object operations, configuration, KMS, identity providers and access rules.
use super::http::{self, ApiResult, Resp};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::{access_rules_api, bucket_cfg_api, bucket_events_api, config_api, idp_api, kms_api};
use super::{object_ops_api, remote_api, replication_api};

/// route dispatches a request of this group; `None` when the route does not belong to it.
pub async fn route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<Resp> {
    if let Some(r) = bucket_route(app, call, s, who).await {
        return Some(http::done(r));
    }
    if let Some(r) = replication_route(app, call, s, who).await {
        return Some(http::done(r));
    }
    other_route(app, call, s, who).await.map(http::done)
}

/// bucket_route dispatches the bucket settings, events and object operations.
async fn bucket_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    if let Some(r) = bucket_settings_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = bucket_security_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = bucket_events_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = object_route(app, call, s, who).await {
        return Some(r);
    }
    object_action_route(app, call, s, who).await
}

/// replication_route dispatches replication rules, remote buckets and the server configuration.
async fn replication_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    if let Some(r) = replication_rules_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = remote_buckets_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = config_route(app, call, s, who).await {
        return Some(r);
    }
    admin_route(app, call, s, who).await
}

/// other_route dispatches KMS, identity providers and access rules.
async fn other_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    if let Some(r) = kms_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = kms_misc_route(app, call, s, who).await {
        return Some(r);
    }
    if let Some(r) = idp_route(app, call, s, who).await {
        return Some(r);
    }
    access_rules_route(app, call, s, who).await
}

async fn bucket_settings_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use bucket_cfg_api as b;
    Some(match (call.method.as_str(), s) {
        ("GET", ["buckets", "max-share-exp"]) => Ok(b::max_share_exp(app)),
        ("GET", ["buckets", n]) => b::info(app, who, n).await,
        ("GET", ["buckets", n, "retention"]) => b::get_retention(app, who, n).await,
        ("PUT", ["buckets", n, "retention"]) => b::set_retention(app, who, n, call).await,
        ("GET", ["buckets", n, "versioning"]) => b::get_versioning(app, who, n).await,
        ("PUT", ["buckets", n, "versioning"]) => b::set_versioning(app, who, n, call).await,
        ("PUT", ["buckets", n, "tags"]) => b::set_tags(app, who, n, call).await,
        _ => return None,
    })
}

async fn bucket_security_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use bucket_cfg_api as b;
    Some(match (call.method.as_str(), s) {
        ("PUT", ["buckets", n, "set-policy"]) => b::set_policy(app, who, n, call).await,
        ("GET", ["buckets", n, "quota"]) => b::get_quota(app, who, n).await,
        ("PUT", ["buckets", n, "quota"]) => b::set_quota(app, who, n, call).await,
        ("POST", ["buckets", n, "encryption", "enable"]) => b::enable_encryption(app, who, n, call).await,
        ("POST", ["buckets", n, "encryption", "disable"]) => b::disable_encryption(app, who, n).await,
        ("GET", ["buckets", n, "encryption", "info"]) => b::encryption_info(app, who, n).await,
        _ => return None,
    })
}

async fn bucket_events_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["buckets", n, "events"]) => bucket_events_api::list(app, who, n).await,
        ("POST", ["buckets", n, "events"]) => bucket_events_api::create(app, who, n, call).await,
        ("DELETE", ["buckets", n, "events", arn]) => bucket_events_api::remove(app, who, n, arn, call).await,
        ("GET", ["buckets", n, "rewind", date]) => bucket_events_api::rewind(app, who, n, date, call).await,
        _ => return None,
    })
}

async fn object_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use object_ops_api as o;
    Some(match (call.method.as_str(), s) {
        ("GET", ["buckets", n, "objects"]) if http::query_bool(&call.query, "with_versions") => {
            o::list_versions(app, who, n, call).await
        }
        ("GET", ["buckets", n, "objects", "share"]) => o::share(app, who, n, call).await,
        ("GET", ["buckets", n, "objects", "metadata"]) => o::metadata(app, who, n, call).await,
        ("PUT", ["buckets", n, "objects", "legalhold"]) => o::legal_hold(app, who, n, call).await,
        _ => return None,
    })
}

async fn object_action_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use object_ops_api as o;
    Some(match (call.method.as_str(), s) {
        ("PUT", ["buckets", n, "objects", "retention"]) => o::retention(app, who, n, call).await,
        ("DELETE", ["buckets", n, "objects", "retention"]) => o::delete_retention(app, who, n, call).await,
        ("PUT", ["buckets", n, "objects", "tags"]) => o::tags(app, who, n, call).await,
        ("PUT", ["buckets", n, "objects", "restore"]) => o::restore(app, who, n, call).await,
        ("POST", ["buckets", n, "objects", "download-multiple"]) => o::download_multiple(app, who, n, call).await,
        _ => return None,
    })
}

async fn replication_rules_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use replication_api as r;
    Some(match (call.method.as_str(), s) {
        ("GET", ["buckets", n, "replication"]) => r::list(app, who, n).await,
        ("GET", ["buckets", n, "replication", id]) => r::get(app, who, n, id).await,
        ("PUT", ["buckets", n, "replication", id]) => r::update(app, who, n, id, call).await,
        ("DELETE", ["buckets", n, "replication", id]) => r::remove(app, who, n, id).await,
        ("DELETE", ["buckets", n, "delete-all-replication-rules"]) => r::remove_all(app, who, n).await,
        ("DELETE", ["buckets", n, "delete-selected-replication-rules"]) => r::remove_selected(app, who, n, call).await,
        ("POST", ["buckets-replication"]) => r::set_multi(app, who, call).await,
        _ => return None,
    })
}

async fn remote_buckets_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("POST", ["list-external-buckets"]) => remote_api::external(app, who, call).await,
        ("GET", ["remote-buckets"]) => remote_api::list(app, who).await,
        ("POST", ["remote-buckets"]) => remote_api::add(app, who, call).await,
        ("GET", ["remote-buckets", n]) => remote_api::details(app, who, n).await,
        ("DELETE", ["remote-buckets", n, arn]) => remote_api::remove(app, who, n, arn).await,
        _ => return None,
    })
}

async fn config_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use config_api as c;
    Some(match (call.method.as_str(), s) {
        ("GET", ["configs"]) => c::list(app, who).await,
        ("GET", ["configs", "export"]) => c::export(app, who).await,
        ("GET", ["configs", n]) => c::info(app, who, n).await,
        ("PUT", ["configs", n]) => c::set(app, who, n, call).await,
        ("POST", ["configs", n, "reset"]) => c::reset(app, who, n).await,
        ("POST", ["configs", "import"]) => c::import(app, who, call).await,
        _ => return None,
    })
}

async fn admin_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use config_api as c;
    Some(match (call.method.as_str(), s) {
        ("POST", ["service", "restart"]) => c::restart(app, who).await,
        ("GET", ["nodes"]) => c::nodes(app, who).await,
        ("GET", ["admin", "arns"]) => c::arns(app, who).await,
        ("GET", ["admin", "notification_endpoints"]) => c::endpoints(app, who).await,
        ("POST", ["admin", "notification_endpoints"]) => c::add_endpoint(app, who, call).await,
        _ => return None,
    })
}

async fn kms_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use kms_api as k;
    Some(match (call.method.as_str(), s) {
        ("GET", ["kms", "status"]) => k::status(app, who).await,
        ("GET", ["kms", "metrics"]) => k::metrics(app, who).await,
        ("GET", ["kms", "apis"]) => k::apis(app, who).await,
        ("GET", ["kms", "version"]) => k::version(app, who).await,
        ("POST", ["kms", "keys"]) => k::create_key(app, who, call).await,
        ("GET", ["kms", "keys"]) => k::list_keys(app, who, call).await,
        ("GET", ["kms", "keys", n]) => k::key_status(app, who, n).await,
        _ => return None,
    })
}

async fn kms_misc_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use kms_api as k;
    Some(match (call.method.as_str(), s) {
        ("GET", ["admin", "info", "widgets", id]) => k::widget(id),
        ("GET", ["logs", "search"]) => k::logs(call).await,
        ("GET", ["releases"]) => k::releases(call),
        _ => return None,
    })
}

async fn idp_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    Some(match (call.method.as_str(), s) {
        ("GET", ["idp", t]) => idp_api::list(app, who, t).await,
        ("POST", ["idp", t]) => idp_api::create(app, who, t, call).await,
        ("GET", ["idp", t, n]) => idp_api::get(app, who, t, n).await,
        ("PUT", ["idp", t, n]) => idp_api::update(app, who, t, n, call).await,
        ("DELETE", ["idp", t, n]) => idp_api::remove(app, who, t, n).await,
        ("POST", ["ldap-entities"]) => idp_api::ldap_entities(app, who, call).await,
        _ => return None,
    })
}

async fn access_rules_route(app: &ConsoleApp, call: &mut Call, s: &[&str], who: &Identity) -> Option<ApiResult> {
    use access_rules_api as a;
    Some(match (call.method.as_str(), s) {
        ("GET", ["bucket-policy", b]) => a::policies(app, who, b).await,
        ("GET", ["bucket-users", b]) => a::users(app, who, b).await,
        ("GET", ["bucket", b, "access-rules"]) => a::list(app, who, b).await,
        ("PUT", ["bucket", b, "access-rules"]) => a::set(app, who, b, call).await,
        ("DELETE", ["bucket", b, "access-rules"]) => a::remove(app, who, b, call).await,
        _ => return None,
    })
}
