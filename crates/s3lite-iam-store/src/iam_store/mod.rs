
#![warn(unused_must_use)]

mod constants;
mod iam_format;
mod iam_format_policy_cache;
mod without_absent;
mod svc_acct_error;
mod iam_store_sys;
mod iam_store_sys_get_lock;
mod iam_store_sys_reload_list;
mod iam_store_sys_policy;
mod iam_store_sys_policy_list;
mod iam_store_sys_list;
mod iam_store_sys_get_policy;
mod iam_store_sys_forget_delete;
mod iam_store_sys_revoke_load;
mod iam_store_sys_get_list;
mod iam_store_sys_add_list;
mod iam_store_sys_list_add;
mod iam_write_guard;
mod group_member_removal;
mod identity_table;
mod deletion_cleanup;
mod shared_removal_cleanup;
mod stored_derived_credentials;
mod parent_user_info;
mod name_predicate;
mod name_decoder;
mod mapping_view;
mod policy_members;
mod stored_identity_key;
mod access_key_load;

pub use constants::{IAM_FORMAT_FILE, IAM_FORMAT_VERSION1, MAX_SERVICE_ACCOUNT_EXPIRY, MIN_SERVICE_ACCOUNT_EXPIRY};
pub use iam_format::IamFormat;
pub(crate) use iam_format_policy_cache::{SharedForm, record_bytes};
pub use iam_format_policy_cache::{
    decoded_name, filter_policies, get_iam_format_file_path, marshal_iam_any,
    new_iam_format_version1, passes, remove_policy_from_cache, save_iam_format,
    set_default_canned_policies, unmarshal_iam_any, updated_service_account_credentials,
};
pub use without_absent::validate_svc_expiration_in_utc;
pub use svc_acct_error::SvcAcctError;
pub use iam_store_sys::IAMStoreSys;
pub use iam_write_guard::IamWriteGuard;
pub use group_member_removal::GroupMemberRemoval;
pub use parent_user_info::ParentUserInfo;
pub use name_predicate::NamePredicate;
pub use name_decoder::NameDecoder;
pub use mapping_view::MappingView;
pub use stored_identity_key::StoredIdentityKey;
pub use s3lite_types::reloc::iam::IAM_CONFIG_GROUPS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_POLICIES_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_POLICY_DB_GROUPS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_POLICY_DB_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_POLICY_DB_SERVICE_ACCOUNTS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_POLICY_DB_USERS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_STS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_CONFIG_USERS_PREFIX;
pub use s3lite_types::reloc::iam::IAM_GROUP_MEMBERS_FILE;
pub use s3lite_types::reloc::iam::IAM_IDENTITY_FILE;
pub use s3lite_types::reloc::iam::IAM_POLICY_FILE;
pub use s3lite_types::reloc::iam::get_user_identity_path;
pub use s3lite_types::reloc::iam::default_policy_doc;
pub use s3lite_types::reloc::iam::get_group_info_path;
pub use s3lite_types::reloc::iam::get_mapped_policy_path;
pub use s3lite_types::reloc::iam::get_policy_doc_path;
pub use s3lite_types::reloc::iam::mapped_policies_to_map;
pub use s3lite_types::reloc::iam::new_group_info;
pub use s3lite_types::reloc::iam::new_mapped_policy;
pub use s3lite_types::reloc::iam::new_policy_doc;
pub use s3lite_types::reloc::iam::new_user_identity;
pub use s3lite_types::reloc::iam::GroupInfo;
pub use s3lite_types::reloc::iam::MappedPolicy;
pub use s3lite_types::reloc::iam::PolicyDoc;
pub use s3lite_types::reloc::iam::UserIdentity;
pub use s3lite_types::reloc::iam::IamWatchEvent;
pub use s3lite_ports::cmd::iam_cache::IamCache;
pub use s3lite_ports::cmd::iam_cache::IamMappingLoader;
pub use s3lite_ports::cmd::iam_cache::new_iam_cache;
pub use crate::ports::iam::IAMStorageAPI;
pub use crate::ports::iam::IamConfigWatcher;
pub use crate::ports::iam::MappedPolicyKey;
pub use s3lite_types::reloc::iam::IamStorageWatcher;


#[cfg(test)]
mod cache_projection_tests;
