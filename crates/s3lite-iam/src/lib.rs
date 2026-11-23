//! s3lite-iam (rank R7): IAM service: IAMSys with its user, group, policy and service-account operations
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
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
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
pub use s3lite_service_core::cmd::*;
pub use s3lite_request_auth::{action_uses_object_version, authorize_request_with_existing_tags_with, authorize_request_with_tags_with};
pub use s3lite_batch::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub use s3lite_iam_store::*;
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

mod iam_sys;
pub use iam_sys::*;

pub(crate) mod lowered;
pub use lowered::*;
pub mod auth_handler_unread_tags;
pub use auth_handler_unread_tags::*;

pub mod iam_replication_protocol;
pub use iam_replication_protocol::*;
pub mod iam_revision_peer;
pub use iam_revision_peer::*;
