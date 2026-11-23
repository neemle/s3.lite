use s3lite_time::Timestamp;
use s3lite_auth::jwt::MapClaims;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader, new_iam_cache};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::domain::types::IamError;
use s3lite_types::reloc::iam::{
    GroupInfo, LDAP_USERS_SYS_TYPE, MappedPolicy, MappedPolicyMap, REG_USER, SRV_USERS_SYS_TYPE,
    STATUS_DISABLED, STATUS_ENABLED, STS_USER, UserIdentity, get_mapped_policy_path,
    new_mapped_policy,
};
use std::collections::HashMap;
use std::sync::Mutex;
use crate::iam_cache::group_user::user;

// ----------------------------------------------------------------------------------------------------------------
// a session of a disabled parent user

pub(crate) fn session_of(parent: &str) -> UserIdentity {
    let mut user_identity = user("sts-key");
    user_identity.credentials.parent_user = parent.to_string();
    user_identity.credentials.session_token = "tok".to_string();
    user_identity.credentials.expiration = Timestamp::now() + std::time::Duration::from_hours(1);
    user_identity
}

#[test]
fn a_session_of_a_disabled_parent_is_dead_until_the_parent_is_enabled_again() {
    let mut iam_cache = new_iam_cache();
    let mut parent = user("stsu");
    iam_cache.iam_users_map.insert("stsu".to_string(), parent.clone());
    let session = session_of("stsu");
    assert!(!iam_cache.parent_disabled(&session.credentials));

    parent.credentials.status = s3lite_auth::auth::ACCOUNT_OFF.to_string();
    iam_cache.iam_users_map.insert("stsu".to_string(), parent.clone());
    assert!(iam_cache.parent_disabled(&session.credentials));

    parent.credentials.status = s3lite_auth::auth::ACCOUNT_ON.to_string();
    iam_cache.iam_users_map.insert("stsu".to_string(), parent);
    assert!(!iam_cache.parent_disabled(&session.credentials));
}

#[test]
fn only_a_session_of_a_known_internal_user_can_have_a_disabled_parent() {
    let mut iam_cache = new_iam_cache();
    let mut off = user("stsu");
    off.credentials.status = s3lite_auth::auth::ACCOUNT_OFF.to_string();
    iam_cache.iam_users_map.insert("stsu".to_string(), off);
    assert!(!iam_cache.parent_disabled(&session_of("ldap-user").credentials), "a parent that is not an internal user");
    let mut not_a_session = session_of("stsu");
    not_a_session.credentials.session_token.clear();
    assert!(!iam_cache.parent_disabled(&not_a_session.credentials), "an access key of the user is judged by its own status");
}
