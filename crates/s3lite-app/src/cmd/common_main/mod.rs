//! PORT OF go-src/cmd/common-main.go (1140 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod server_debug_log_tests;
#[cfg(test)]
mod build_server_ctxt_tests;
#[cfg(test)]
mod read_from_secret_tests;
#[cfg(test)]
mod handle_kms_config_tests;
#[cfg(test)]
pub(crate) use handle_kms_config_tests::app_with_mac_replies;

mod server_ctxt;
mod env_handle;
mod handle_root;
mod env_kv;
mod constants;
mod default_key_store;

pub use server_ctxt::init;
pub(crate) use server_ctxt::{build_server_ctxt, handle_common_args, run_dns_cache};
#[cfg(test)]
pub(crate) use server_ctxt::{dns_refresh_interval, is_valid_env_name, new_config_dir, refresh_dns_cache, trim_export_prefix};
pub(crate) use env_handle::{init_vendor_before_files, load_env_vars_from_files, server_handle_early_env_vars, server_handle_env_vars, warn_legacy_env_names};
#[cfg(test)]
pub(crate) use env_handle::{init_meta_prefix, init_sys_dirs, init_vendor, pars_env_entry, read_from_secret, srv_environ_from_file};
pub(crate) use handle_root::{auto_generate_root_credentials, get_tls_config, handle_kms_config, load_root_credentials};
#[cfg(test)]
pub(crate) use handle_root::ensure_default_key;
pub(crate) use env_kv::EnvKV;
pub(crate) use default_key_store::DefaultKeyStore;

#[cfg(test)]
use handle_root::{check_root_credential_env, handle_public_i_ps_env, is_valid_xnet_url_endpoint};
