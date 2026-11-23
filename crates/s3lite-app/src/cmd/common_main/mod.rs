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

mod server_ctxt;
mod env_handle;
mod handle_root;
mod env_kv;
mod constants;
mod default_key_store;

pub use server_ctxt::init;
pub(crate) use server_ctxt::{
    build_server_ctxt, dns_refresh_interval, handle_common_args, is_valid_env_name,
    new_config_dir, refresh_dns_cache, run_dns_cache, trim_export_prefix,
};
pub(crate) use env_handle::{
    init_meta_prefix, init_sys_dirs, load_env_vars_from_files, pars_env_entry, read_from_secret,
    server_handle_early_env_vars, server_handle_env_vars, srv_environ_from_file,
    warn_legacy_env_names,
};
pub(crate) use handle_root::{
    auto_generate_root_credentials, ensure_default_key, get_tls_config, handle_kms_config,
    load_root_credentials,
};
pub(crate) use env_kv::EnvKV;
pub(crate) use default_key_store::DefaultKeyStore;

use handle_root::{check_root_credential_env, handle_public_i_ps_env, is_valid_xnet_url_endpoint};
use constants::{DOCKER_SECRETS_DIR};
