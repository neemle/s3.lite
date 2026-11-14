//! Route table of the console REST API (generated from web/swagger.yml): answers unknown paths with the go-swagger
//! 404 and wrong methods with its 405, before any session check, like the Go console router.

/// ROUTES lists (method, path pattern); `{}` is a path parameter.
pub const ROUTES: &[(&str, &str)] = &[
    ("GET", "/login"),
    ("POST", "/login"),
    ("POST", "/login/oauth2/auth"),
    ("POST", "/logout"),
    ("GET", "/session"),
    ("POST", "/account/change-password"),
    ("POST", "/account/change-user-password"),
    ("GET", "/buckets"),
    ("POST", "/buckets"),
    ("GET", "/buckets/{}"),
    ("DELETE", "/buckets/{}"),
    ("GET", "/buckets/{}/retention"),
    ("PUT", "/buckets/{}/retention"),
    ("GET", "/buckets/{}/objects"),
    ("DELETE", "/buckets/{}/objects"),
    ("POST", "/buckets/{}/delete-objects"),
    ("POST", "/buckets/{}/objects/upload"),
    ("POST", "/buckets/{}/objects/download-multiple"),
    ("GET", "/buckets/{}/objects/download"),
    ("GET", "/buckets/{}/objects/share"),
    ("PUT", "/buckets/{}/objects/legalhold"),
    ("PUT", "/buckets/{}/objects/retention"),
    ("DELETE", "/buckets/{}/objects/retention"),
    ("PUT", "/buckets/{}/objects/tags"),
    ("PUT", "/buckets/{}/objects/restore"),
    ("GET", "/buckets/{}/objects/metadata"),
    ("PUT", "/buckets/{}/tags"),
    ("PUT", "/buckets/{}/set-policy"),
    ("GET", "/buckets/{}/quota"),
    ("PUT", "/buckets/{}/quota"),
    ("GET", "/buckets/{}/events"),
    ("POST", "/buckets/{}/events"),
    ("DELETE", "/buckets/{}/events/{}"),
    ("GET", "/buckets/{}/replication"),
    ("GET", "/buckets/{}/replication/{}"),
    ("PUT", "/buckets/{}/replication/{}"),
    ("DELETE", "/buckets/{}/replication/{}"),
    ("DELETE", "/buckets/{}/delete-all-replication-rules"),
    ("DELETE", "/buckets/{}/delete-selected-replication-rules"),
    ("GET", "/buckets/{}/versioning"),
    ("PUT", "/buckets/{}/versioning"),
    ("GET", "/buckets/{}/object-locking"),
    ("POST", "/buckets/{}/encryption/enable"),
    ("POST", "/buckets/{}/encryption/disable"),
    ("GET", "/buckets/{}/encryption/info"),
    ("GET", "/buckets/{}/rewind/{}"),
    ("GET", "/buckets/max-share-exp"),
    ("POST", "/list-external-buckets"),
    ("POST", "/buckets-replication"),
    ("GET", "/service-accounts"),
    ("POST", "/service-accounts"),
    ("POST", "/service-account-credentials"),
    ("DELETE", "/service-accounts/delete-multi"),
    ("GET", "/service-accounts/{}"),
    ("PUT", "/service-accounts/{}"),
    ("DELETE", "/service-accounts/{}"),
    ("GET", "/users"),
    ("POST", "/users"),
    ("POST", "/users/service-accounts"),
    ("GET", "/user/{}"),
    ("PUT", "/user/{}"),
    ("DELETE", "/user/{}"),
    ("PUT", "/user/{}/groups"),
    ("GET", "/user/policy"),
    ("GET", "/user/{}/policies"),
    ("GET", "/user/{}/service-accounts"),
    ("POST", "/user/{}/service-accounts"),
    ("POST", "/user/{}/service-account-credentials"),
    ("PUT", "/users-groups-bulk"),
    ("GET", "/groups"),
    ("POST", "/groups"),
    ("GET", "/group/{}"),
    ("DELETE", "/group/{}"),
    ("PUT", "/group/{}"),
    ("GET", "/policies"),
    ("POST", "/policies"),
    ("GET", "/policies/{}/users"),
    ("GET", "/policies/{}/groups"),
    ("GET", "/bucket-policy/{}"),
    ("PUT", "/bucket/{}/access-rules"),
    ("GET", "/bucket/{}/access-rules"),
    ("DELETE", "/bucket/{}/access-rules"),
    ("GET", "/bucket-users/{}"),
    ("GET", "/policy/{}"),
    ("DELETE", "/policy/{}"),
    ("GET", "/configs"),
    ("PUT", "/set-policy"),
    ("PUT", "/set-policy-multi"),
    ("GET", "/configs/{}"),
    ("PUT", "/configs/{}"),
    ("POST", "/configs/{}/reset"),
    ("GET", "/configs/export"),
    ("POST", "/configs/import"),
    ("POST", "/service/restart"),
    ("GET", "/admin/info"),
    ("GET", "/admin/info/widgets/{}"),
    ("GET", "/admin/arns"),
    ("GET", "/admin/notification_endpoints"),
    ("POST", "/admin/notification_endpoints"),
    ("GET", "/nodes"),
    ("GET", "/remote-buckets"),
    ("POST", "/remote-buckets"),
    ("GET", "/remote-buckets/{}"),
    ("DELETE", "/remote-buckets/{}/{}"),
    ("GET", "/logs/search"),
    ("GET", "/kms/status"),
    ("GET", "/kms/metrics"),
    ("GET", "/kms/apis"),
    ("GET", "/kms/version"),
    ("POST", "/kms/keys"),
    ("GET", "/kms/keys"),
    ("GET", "/kms/keys/{}"),
    ("GET", "/admin/inspect"),
    ("POST", "/idp/{}"),
    ("GET", "/idp/{}"),
    ("GET", "/idp/{}/{}"),
    ("DELETE", "/idp/{}/{}"),
    ("PUT", "/idp/{}/{}"),
    ("POST", "/ldap-entities"),
    ("GET", "/releases"),
    ("GET", "/download-shared-object/{}"),
];

fn matches(pattern: &str, segs: &[&str]) -> Option<usize> {
    let parts: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() != segs.len() {
        return None;
    }
    let mut wild = 0;
    for (p, s) in parts.iter().zip(segs) {
        if *p == "{}" {
            wild += 1;
        } else if p != s {
            return None;
        }
    }
    Some(wild)
}

/// Lookup is the outcome of matching a request against the route table.
#[derive(Debug, PartialEq, Eq)]
pub enum Lookup {
    /// the method and path are a known operation.
    Known,
    /// no operation has this path.
    NoPath,
    /// the path exists but not for this method; the allowed methods.
    WrongMethod(Vec<&'static str>),
}

/// lookup matches the method and path segments (below `/api/v1`) with the route table; the most specific
/// pattern wins, like the static-before-parameter order of the go-swagger router.
pub fn lookup(method: &str, segs: &[&str]) -> Lookup {
    let hits: Vec<(&str, usize)> = ROUTES.iter().filter_map(|(m, p)| matches(p, segs).map(|w| (*m, w))).collect();
    let Some(best) = hits.iter().map(|(_, w)| *w).min() else { return Lookup::NoPath };
    let mut allowed: Vec<&'static str> = ROUTES
        .iter()
        .filter(|(_, p)| matches(p, segs) == Some(best))
        .map(|(m, _)| *m)
        .collect();
    allowed.sort_unstable();
    if allowed.contains(&method) || hits.iter().any(|(m, _)| *m == method) {
        return Lookup::Known;
    }
    Lookup::WrongMethod(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_routes_win_over_parameters() {
        assert_eq!(lookup("GET", &["buckets", "max-share-exp"]), Lookup::Known);
        assert_eq!(lookup("DELETE", &["buckets", "max-share-exp"]), Lookup::Known);
        assert_eq!(lookup("GET", &["user", "policy"]), Lookup::Known);
    }

    #[test]
    fn unknown_path_and_wrong_method() {
        assert_eq!(lookup("GET", &["nosuch"]), Lookup::NoPath);
        assert_eq!(lookup("DELETE", &["configs"]), Lookup::WrongMethod(vec!["GET"]));
        assert_eq!(lookup("GET", &["list-external-buckets"]), Lookup::WrongMethod(vec!["POST"]));
    }
}
