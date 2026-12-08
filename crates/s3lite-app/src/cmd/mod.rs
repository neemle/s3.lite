//! The process entry of the composition root: the reference files of package `cmd` that start and configure the server
//! (`main`, `server_main`, `common_main`, `signals`, the rlimit and start-up banner helpers and the two CLI
//! sub-commands). Everything else of the package lives in `s3lite-services` (application) and `s3lite-api` (inbound).
#![warn(unused_must_use)]

// Names of the library crates the entry files use (private `use`: visible to the child modules through their
// `use super::*`, not re-exported); the layered `cmd` namespace of the crates is the same technique.
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_types::reloc::{
    erasure::*, hostnet::*, layout::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
// The application and inbound layers (the whole `cmd` namespace of s3lite-services is part of s3lite-api's).
use s3lite_api::cmd::*;

/// The process state the boot code works on: handed down from `main` so no function below reaches for a process-wide accessor.
pub(crate) type App = &'static AppState;

pub mod cli;
pub use cli::StartArgs;
pub(crate) mod boot_error;
pub(crate) use boot_error::*;
pub(crate) mod boot;
pub(crate) use boot::*;
pub(crate) mod wire;
pub(crate) use wire::*;
pub(crate) mod common_main;
pub use common_main::*;
pub(crate) mod process_handles;
pub(crate) use process_handles::*;
pub use process_handles::RestartFn;
pub(crate) mod healthcheck_main;
pub(crate) use healthcheck_main::*;
pub mod main;
pub(crate) use main::*;
pub(crate) mod server_main;
pub use server_main::*;
pub(crate) mod server_rlimit;
pub(crate) use server_rlimit::*;
pub(crate) mod server_startup_msg;
pub(crate) use server_startup_msg::*;
pub(crate) mod signals;
pub(crate) use signals::*;
