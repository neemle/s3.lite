//! Relocation step: see `reloc/mod.rs`.

#![warn(unused_must_use)]

mod constants;
mod path_policy;
mod iam_watch_event;
pub(crate) mod wire_time_map;
mod user_identity;
mod group_info;
mod mapped_policy;
mod mapped_policy_map;
mod policy_doc;
mod iam_user_type;
mod users_sys_type;
mod iam_storage_watcher;
mod iam_revision;
mod iam_revision_index;
mod iam_parent_revision;
mod iam_revision_index_state;
mod new_service_account_opts;
mod update_service_account_opts;

pub use constants::{
    EXP_CLAIM, IAM_CONFIG_GROUPS_PREFIX, IAM_CONFIG_POLICIES_PREFIX,
    IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX, IAM_CONFIG_POLICY_DB_GROUPS_PREFIX,
    IAM_CONFIG_POLICY_DB_PREFIX, IAM_CONFIG_POLICY_DB_SERVICE_ACCOUNTS_PREFIX,
    IAM_CONFIG_POLICY_DB_USERS_PREFIX, IAM_CONFIG_PREFIX, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX,
    IAM_CONFIG_STS_PREFIX, IAM_CONFIG_USERS_PREFIX, IAM_GROUP_MEMBERS_FILE, IAM_IDENTITY_FILE,
    IAM_POLICY_FILE, LDAP_ACTUAL_USER, LDAP_ATTRIB_PREFIX, LDAP_USER, LDAP_USERS_SYS_TYPE,
    LDAP_USER_N, REG_USER, SRV_USERS_SYS_TYPE, STATUS_DISABLED, STATUS_ENABLED, STS_USER,
    SVC_USER, UNKNOWN_IAM_USER_TYPE,
};
pub use path_policy::{
    default_policy_doc, get_group_info_path, get_mapped_policy_path, get_policy_doc_path,
    get_user_identity_path, iam_mapping_parent_path, is_iam_root_record_path, mapped_policies_to_map,
    new_group_info, new_mapped_policy, new_policy_doc, new_user_identity, snapshot,
};
pub(super) use path_policy::iam_store_is_zero;
pub use iam_watch_event::IamWatchEvent;
pub use user_identity::UserIdentity;
pub use group_info::GroupInfo;
pub use mapped_policy::MappedPolicy;
pub use mapped_policy_map::MappedPolicyMap;
pub use policy_doc::{PolicyDoc, shared_policy_form, whole_built_in};
pub use iam_user_type::IAMUserType;
pub use users_sys_type::UsersSysType;
pub use iam_storage_watcher::IamStorageWatcher;
pub use iam_revision::IamRevision;
pub use iam_revision_index::IamRevisionIndex;
pub use iam_parent_revision::IamParentRevision;
pub use iam_revision_index_state::IamRevisionIndexState;
pub use new_service_account_opts::NewServiceAccountOpts;
pub use update_service_account_opts::UpdateServiceAccountOpts;

