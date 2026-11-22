//! s3lite-iam (rank R7): IAM service: IAMSys with its user, group, policy and service-account operations
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::iam::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_service_core::cmd::*;
use s3lite_service_core::{admin_types, domain, internal, pkg, s3_client};
mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
mod cmd {
    
}

mod iam;
pub use iam::*;
