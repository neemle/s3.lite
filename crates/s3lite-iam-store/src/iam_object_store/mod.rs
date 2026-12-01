//! PORT OF go-src/cmd/iam-object-store.go (956 lines)

#![warn(unused_must_use)]

mod iam_object_store;
mod iam_object_store_load;
mod iam_config;
mod constants;
mod object_store_load;
mod config_item_lister;
mod iam_object_store_identities;

#[cfg(test)]
pub(crate) mod object_backend_tests;

pub use iam_object_store::IAMObjectStore;
pub use iam_config::{
    absent_as, absent_when_stale, find_second_index, iam_config_name_unstorable, iam_users_prefix,
    list_iam_config_items, new_iam_object_store, policy_db_prefix, split_path,
};
pub use constants::{
    GROUPS_LIST_KEY, MAX_IAM_LOAD_OP_TIME, POLICIES_LIST_KEY, POLICY_DBSTS_USERS_LIST_KEY,
    POLICY_DB_GROUPS_LIST_KEY, POLICY_DB_PREFIX, POLICY_DB_USERS_LIST_KEY, STS_LIST_KEY,
    SVC_ACC_LIST_KEY, USERS_LIST_KEY,
};

