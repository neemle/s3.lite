use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, parent_or_self};
use crate::internal::auth;
use crate::admin_types;
use crate::pkg::policy;

/// An entry of the service account list of an LDAP user.
pub(super) fn service_key_info(svc: &auth::Credentials) -> admin_types::ServiceAccountInfo {
    admin_types::ServiceAccountInfo { access_key: svc.access_key.clone(), expiration: Some(svc.expiration), name: svc.name.clone(), description: svc.description.clone(), ..Default::default() }
}

/// Which access keys the list of one user asks for, as (STS keys, service accounts): `sts-only`, `svcacc-only`, else both.
pub fn ldap_list_kinds(list_type: &str) -> (bool, bool) {
    match list_type {
        "sts-only" => (true, false),
        "svcacc-only" => (false, true),
        _ => (true, true),
    }
}
