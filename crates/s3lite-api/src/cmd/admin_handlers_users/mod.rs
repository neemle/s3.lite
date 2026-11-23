//! PORT OF go-src/cmd/admin-handlers-users.go (3103 lines)

#![warn(unused_must_use)]

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "bytes", "context", "encoding/json", "errors", "fmt", "io", "maps", "net/http", "os", "slices",
// "sort", "strconv", "strings", "time", "unicode/utf8"
// "github.com/klauspost/compress/zip"
// "madmin-go/v3"
// "internal/auth"
// "internal/config/dns"
// "internal/logger"
// "mux"
// xldap "pkg/ldap"
// "pkg/policy"
// "github.com/puzpuzpuz/xsync/v3"












// err == errX / errors.Is(err, errX) helper (sentinel errors compared by message)
macro_rules! err_eq {
    ($e:expr_2021, $s:expr_2021) => {
        ($e).to_string() == ($s).to_string()
    };
}

mod constants;
mod item_account;
pub(crate) mod service_policy;
mod admin_api_handlers;
mod service_account_create_handlers;
mod service_account_info_handlers;
mod account_info_handlers;
mod canned_policy_handlers;
mod iam_export_import_handlers;
mod failable;
mod service_account_call;
mod iam_import;
mod mapping;
mod admin_api_handlers_5_attach_detach_policy_builtin;

pub use constants::{ALL_POLICIES_FILE, ALL_SVC_ACCTS_FILE, IAM_ASSETS_DIR, IAM_EXPORT_FILES};
#[cfg(test)]
pub(crate) use constants::{ALL_GROUPS_FILE, ALL_USERS_FILE, GROUP_POLICY_MAPPINGS_FILE, STS_USER_POLICY_MAPPINGS_FILE, USER_POLICY_MAPPINGS_FILE};
pub use item_account::{
    access_key_info, access_key_list_kinds, add_service_account_resp, group_change_item,
    is_attach_operation, mapped_policy_names, new_service_account_item, policy_association_resp,
    service_account_info, set_group_status_admin_action, set_user_status_admin_action,
    user_change_item,
};
pub use service_policy::{add_expiration_to_cond_values, encode_json_line};
pub(crate) use service_account_call::ServiceAccountCall;

