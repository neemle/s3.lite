//! The process entry of the composition root: the Go files of package `cmd` that start and configure the server
//! (`main`, `server_main`, `common_main`, `signals`, the rlimit and start-up banner helpers and the two CLI
//! sub-commands). Everything else of the Go package lives in `s3lite-services` (application) and `s3lite-api` (inbound).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Names of the library crates the entry files use (private `use`: visible to the child modules through their
// `use super::*`, not re-exported); the layered `cmd` namespace of the crates is the same technique.
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_gateway_ftp::cmd::{startFTPServer, startSFTPServer};
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, readers::*,
    replication::*, reserved::*, usage::*, usage_cache::*, xl_consts::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
// The application and inbound layers (the whole `cmd` namespace of s3lite-services is part of s3lite-api's).
use s3lite_api::cmd::*;

/// The process state the boot code works on: handed down from `main` so no function below reaches for `app()`.
pub type App = &'static AppState;

pub mod cli;
pub use cli::StartArgs;
pub mod boot;
pub use boot::*;
pub mod wire;
pub use wire::*;
pub mod common_main;
pub use common_main::*;
pub mod process_handles;
pub use process_handles::*;
pub mod fmt_gen;
pub use fmt_gen::*;
pub mod healthcheck_main;
pub use healthcheck_main::*;
pub mod main;
pub use main::*;
pub mod server_main;
pub use server_main::*;
pub mod server_rlimit;
pub use server_rlimit::*;
pub mod server_startup_msg;
pub use server_startup_msg::*;
pub mod signals;
pub use signals::*;
