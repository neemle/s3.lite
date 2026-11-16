//! Installers of the environments (`*Env` traits) of the lower crates `s3lite-types`, `s3lite-rpc-client`,
//! `s3lite-metacache`, `s3lite-xl-storage` and `s3lite-erasure`. They read the process-wide statics (`globalXxx`) and call
//! the services back, so they live next to the statics; the root composition calls [`install_lower_envs`] once from
//! `bootstrap::init_all` (the old `bootstrap::<name>_env` paths stay as facades).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod types_env;
pub mod rpc_client_env;
pub mod metacache_env;
pub mod xl_storage_env;
pub mod erasure_env;

/// Installs the five environments of the lower crates (first install of each wins).
pub fn install_lower_envs() {
    types_env::install_server_env();
    rpc_client_env::install_rpc_client_env();
    metacache_env::install_metacache_env();
    xl_storage_env::install_xl_storage_env();
    erasure_env::install_erasure_env();
}

/// The names of the lower crates' `cmd` namespaces that the installers (and the services they call) use.
pub(crate) mod lower {
    pub use s3lite_types::cmd::*;
    pub use s3lite_types::domain::types::*;
    pub use s3lite_ports::cmd::*;
    pub use s3lite_xl_storage::cmd::*;
    pub use s3lite_metacache::cmd::{metacache_bucket::*, metacache_entries::*, metacache_manager::*, metacache_marker::*};
    pub use s3lite_rpc_client::cmd::*;
    pub use s3lite_rpc_proto::cmd::*;
    pub use s3lite_erasure::cmd::*;
}
