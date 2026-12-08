//! s3lite-request-auth (rank R7): Request authentication: AWS signature v2/v4 verification, JWT, the authorization of a request against IAM and bucket policy
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, hostnet::*, layout::*, locking::*, misc::*, reserved::*, usage::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod authority;
pub use authority::*;
pub mod auth_handler;
pub use auth_handler::*;
pub mod sigv4_verify;
pub use sigv4_verify::*;
pub mod jwt;
pub use jwt::*;

pub(crate) mod lowered;
pub use lowered::*;

#[cfg(test)]
mod tests;
