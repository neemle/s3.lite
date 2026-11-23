#![warn(unused_must_use)]

// ---------------------------------------------------------------------------------------------
// Shared helpers for the whole admin_types part-B shim (also used by site_replication.rs, account.rs).
// ---------------------------------------------------------------------------------------------

/// Defines a Go-style `type X string` as a cheap newtype around `Cow<'static, str>` so that
/// `pub const Foo: X = X::from_static("..")` works, plus `X::from(&str/String)`, `Display`,
/// comparisons against `X`, `str`, `&str` and `String`, and use as a HashMap key.
macro_rules! str_newtype {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub std::borrow::Cow<'static, str>);

        impl Default for $name {
            fn default() -> Self {
                $name(std::borrow::Cow::Borrowed(""))
            }
        }
        impl $name {
            pub const fn from_static(text: &'static str) -> Self {
                $name(std::borrow::Cow::Borrowed(text))
            }
            pub fn as_str(&self) -> &str {
                &*self.0
            }
            pub fn string(&self) -> String {
                self.0.to_string()
            }
            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&*self.0)
            }
        }
        impl From<&str> for $name {
            fn from(text: &str) -> Self {
                $name(std::borrow::Cow::Owned(text.to_string()))
            }
        }
        impl From<&String> for $name {
            fn from(text: &String) -> Self {
                $name(std::borrow::Cow::Owned(text.clone()))
            }
        }
        impl From<String> for $name {
            fn from(text: String) -> Self {
                $name(std::borrow::Cow::Owned(text))
            }
        }
        impl From<std::borrow::Cow<'static, str>> for $name {
            fn from(text: std::borrow::Cow<'static, str>) -> Self {
                $name(text)
            }
        }
        impl From<$name> for String {
            fn from(text: $name) -> String {
                text.0.into_owned()
            }
        }
        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &*self.0
            }
        }
        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                &*self.0 == other
            }
        }
        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                &*self.0 == *other
            }
        }
        impl PartialEq<String> for $name {
            fn eq(&self, other: &String) -> bool {
                &*self.0 == other.as_str()
            }
        }
    };
}

pub(crate) mod admin_rawjson;
mod constants;
mod user_auth_info;
mod user_info;
mod ser_nil;
mod add_or_update_user_req;
mod group_add_remove;
mod group_desc;
mod credentials;
mod add_service_account_req;
mod add_service_account_resp;
mod service_account_info;
mod list_service_accounts_resp;
mod update_service_account_req;
mod info_service_account_resp;
mod temporary_account_info_resp;
mod open_id_specific_access_key_info;
mod ldap_specific_access_key_info;
mod info_access_key_resp;
mod list_access_keys_resp;
mod list_access_keys_ldap_resp;
mod open_id_user_access_keys;
mod list_access_keys_open_id_resp;
mod policy_info;
mod policy_association_req;
mod policy_association_resp;
mod policy_entities_query;
mod user_policy_entities;
mod group_policy_entities;
mod policy_entities;
mod policy_entities_result;
mod iam_entities;
mod iam_err_entities;
mod iam_err_entity_json;
mod iam_err_policy_entity_json;
mod iam_err_entity;
mod iam_err_policy_entity;
mod import_iam_result;

pub use constants::{
    ACCESS_KEY_LIST_ALL, ACCESS_KEY_LIST_STS_ONLY, ACCESS_KEY_LIST_SVCACC_ONLY,
    ACCESS_KEY_LIST_USERS_ONLY, ACCOUNT_DISABLED, ACCOUNT_ENABLED, GROUP_DISABLED, GROUP_ENABLED,
};
pub use user_auth_info::UserAuthInfo;
pub use user_info::UserInfo;
pub(crate) use ser_nil::{de_hmap_nil, de_vec_nil, ser_go_time, ser_hmap_nil, ser_vec_nil};
pub use add_or_update_user_req::AddOrUpdateUserReq;
pub use group_add_remove::GroupAddRemove;
pub use group_desc::GroupDesc;
pub use credentials::Credentials;
pub use add_service_account_req::AddServiceAccountReq;
pub use add_service_account_resp::AddServiceAccountResp;
pub use service_account_info::ServiceAccountInfo;
pub use list_service_accounts_resp::ListServiceAccountsResp;
pub use update_service_account_req::UpdateServiceAccountReq;
pub use info_service_account_resp::InfoServiceAccountResp;
pub use temporary_account_info_resp::TemporaryAccountInfoResp;
pub use open_id_specific_access_key_info::OpenIDSpecificAccessKeyInfo;
pub use ldap_specific_access_key_info::LDAPSpecificAccessKeyInfo;
pub use info_access_key_resp::InfoAccessKeyResp;
pub use list_access_keys_resp::ListAccessKeysResp;
pub use list_access_keys_ldap_resp::ListAccessKeysLDAPResp;
pub use open_id_user_access_keys::OpenIDUserAccessKeys;
pub use list_access_keys_open_id_resp::ListAccessKeysOpenIDResp;
pub use policy_info::PolicyInfo;
pub use policy_association_req::PolicyAssociationReq;
pub use policy_association_resp::PolicyAssociationResp;
pub use policy_entities_query::PolicyEntitiesQuery;
pub use user_policy_entities::UserPolicyEntities;
pub use group_policy_entities::GroupPolicyEntities;
pub use policy_entities::PolicyEntities;
pub use policy_entities_result::PolicyEntitiesResult;
pub use iam_entities::IAMEntities;
pub use iam_err_entities::IAMErrEntities;
pub use iam_err_entity::IAMErrEntity;
pub use iam_err_policy_entity::IAMErrPolicyEntity;
pub use import_iam_result::ImportIAMResult;
pub(crate) use str_newtype;

use ser_nil::{iam_err_str};
use iam_err_entity_json::{IAMErrEntityJson};
use iam_err_policy_entity_json::{IAMErrPolicyEntityJson};

use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// AccountStatus
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// AccountStatus - account status.
    AccountStatus
);

// ---------------------------------------------------------------------------------------------
// Groups
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// GroupStatus - group status.
    GroupStatus
);
