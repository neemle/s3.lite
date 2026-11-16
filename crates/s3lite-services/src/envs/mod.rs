//! Installers of the environments (`*Env` traits) of the lower crates `s3lite-types` and `s3lite-metacache` (the
//! `s3lite-erasure`, `s3lite-rpc-client` and `s3lite-xl-storage` hosts are passed to the engine, the clients and the
//! drives through `ObjectLayerDeps` and the constructors). They read the process-wide statics (`globalXxx`) and call
//! the services back, so they live next to the statics; the root composition calls [`install_lower_envs`] once from
//! `bootstrap::init_all` (the old `bootstrap::<name>_env` paths stay as facades).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod types_env;
pub mod metacache_env;

/// Installs the two environments of the lower crates (first install of each wins).
pub fn install_lower_envs() {
    types_env::install_server_env();
    metacache_env::install_metacache_env();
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
