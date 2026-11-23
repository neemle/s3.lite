//! The process entry of the composition root: the Go files of package `cmd` that start and configure the server
//! (`main`, `server_main`, `common_main`, `signals`, the rlimit and start-up banner helpers and the two CLI
//! sub-commands). Everything else of the Go package lives in `s3lite-services` (application) and `s3lite-api` (inbound).
#![warn(unused_must_use)]

// Names of the library crates the entry files use (private `use`: visible to the child modules through their
// `use super::*`, not re-exported); the layered `cmd` namespace of the crates is the same technique.
use base64::Engine as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
// The application and inbound layers (the whole `cmd` namespace of s3lite-services is part of s3lite-api's).
use s3lite_services::cmd::AppState;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_services::cmd::Type as _;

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
