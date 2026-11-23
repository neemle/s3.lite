//! s3lite-notify-svc (rank R7): Cluster notification system: the fan-out of cluster-wide changes, queries and signals to the peer nodes
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_types::reloc::iam::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_service_core::cmd::*;
use s3lite_service_core::{admin_types, internal, pkg};
mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
mod cmd {
    
}

pub mod notification;
pub use notification::*;
pub mod event_notifier;
pub use event_notifier::*;
