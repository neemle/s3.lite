//! PORT OF go-src/cmd/utils.go (1184 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

#[cfg(test)]
mod audit_context_tests;

mod err_resp;
mod http_transport;
mod strings_prefix;
mod object_err_view;
mod constants;
mod audit_log_options;

pub(crate) use http_transport::transport_or_default;

pub use err_resp::{
    clone_mss, conn_settings_of, error_resp_to_object_error, wire_uuid_parse_err, has_space_be,
    is_err, is_err_ignored, is_file, is_max_object_size, is_min_allowed_part_size,
    new_internode_http_transport, object_err_view, resp_to_object_error,
    validate_length_and_checksum,
};
pub use http_transport::{
    audit_log_internal, get_srv_mode, iam_policy_claim_name_sa, lcp, lcp_suffix,
    likely_unescape_generic, new_context, new_http_transport_with_client_certs,
    new_http_transport_with_timeout, new_remote_target_http_transport, new_tls_config,
    total_node_count, trim_leading_slash, unescape_generic, update_req_context,
};
pub use strings_prefix::{filter_storage_class, sleep_context, strings_has_prefix_fold};
pub use object_err_view::ObjectErrView;
pub use constants::{DEFAULT_DIAL_TIMEOUT, GLOBAL_MAX_OBJECT_SIZE, GLOBAL_MIN_PART_SIZE};
pub use audit_log_options::AuditLogOptions;
pub use crate::domain::kernel::objnames::path2_bucket_object;
pub use crate::domain::kernel::objnames::path2_bucket_object_with_base_path;
pub use crate::domain::kernel::objnames::GLOBAL_MAX_PART_ID;
pub use crate::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
pub use crate::domain::kernel::miscutil::utc_now;
pub use crate::domain::kernel::miscutil::ceil_frac;
pub use crate::domain::kernel::miscutil::ItemOrErr;
pub use crate::domain::kernel::miscutil::unwrap_all;
pub use crate::domain::kernel::objnames::decode_dir_object;
pub use crate::domain::kernel::objnames::encode_dir_object;
pub use crate::domain::kernel::objnames::is_dir_object;
pub use crate::domain::kernel::objnames::is_max_part_id;
pub use crate::domain::kernel::objnames::path_clean;

