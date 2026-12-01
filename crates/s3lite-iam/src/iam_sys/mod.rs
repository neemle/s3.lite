//! PORT OF go-src/cmd/iam.go (2713 lines)

#![warn(unused_must_use)]

mod iam_sys;
mod iam_sys_iam_secret_keys;
mod iam_sys_start_list;
mod iam_sys_list_delete;
mod iam_sys_get_list;
mod iam_sys_get_purge;
mod iam_sys_get_normalize;
mod iam_sys_policy_ldap;
mod iam_sys_is_combined;
mod iam_sys_get_is;
mod iam_sys_batch;
mod service_account;
mod provider_init;
mod refresh_schedule;
mod watched_record;
mod constants;
mod claims;
mod ldap_credential_index;
mod keypair_normalizer;
mod mapping_import;
mod policy_mapping_change;
mod iam_store_slots;
mod iam_sys_directory_reload;
mod iam_sys_initialization;

pub use iam_sys::IAMSys;
pub use service_account::{iam_system, log_peer_failures, new_iam_handle, new_iam_sys_with, zero_time};
pub use iam_store_slots::IamStoreSlots;
pub use s3lite_types::reloc::iam::STATUS_DISABLED;
pub use s3lite_types::reloc::iam::STATUS_ENABLED;
pub use s3lite_types::reloc::iam::LDAP_USERS_SYS_TYPE;
pub use s3lite_types::reloc::iam::SRV_USERS_SYS_TYPE;
pub use s3lite_types::reloc::iam::UsersSysType;
pub use s3lite_types::reloc::iam::NewServiceAccountOpts;
pub use s3lite_types::reloc::iam::UpdateServiceAccountOpts;
pub use s3lite_types::reloc::iam::REG_USER;
pub use s3lite_types::reloc::iam::STS_USER;
pub use s3lite_types::reloc::iam::SVC_USER;
pub use s3lite_types::reloc::iam::UNKNOWN_IAM_USER_TYPE;
pub use s3lite_types::reloc::iam::IAMUserType;



s3lite_service_core::impl_hub_any!(IAMSys);

#[cfg(test)]
mod identity_unit_tests;
#[cfg(test)]
mod delete_notify_tests;
#[cfg(test)]
#[path = "tests/support.rs"]
pub(crate) mod test_support;
#[cfg(test)]
mod administration_tests;
#[cfg(test)]
mod cache_workflow_tests;
#[cfg(test)]
mod authorization_tests;
#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod directory_refresh_tests;
#[cfg(test)]
mod replication_workflow_tests;
#[cfg(test)]
mod ldap_policy_tests;
#[cfg(test)]
mod object_boot_tests;
#[cfg(test)]
mod uninitialized_store_tests;
#[cfg(test)]
mod ldap_credential_tests;
#[cfg(test)]
#[path = "tests/object_layer.rs"]
mod test_objects;
#[cfg(test)]
mod batch_policy_scope_tests;
#[cfg(test)]
mod entity_membership_tests;
#[cfg(test)]
mod account_lookup_tests;
mod service_account_status_tests;
#[cfg(test)]
mod store_outage_tests;
#[cfg(test)]
mod read_failure_tests;
#[cfg(test)]
mod provider_settings_tests;
#[cfg(test)]
mod directory_purge_tests;
