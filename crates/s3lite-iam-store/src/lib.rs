//! s3lite-iam-store (rank R7): IAM store: the cached identities, policies and groups of a node (IAMStoreSys), their persistence in the object layer or etcd, and the revision protocol that orders the changes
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
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
pub use s3lite_service_core::cmd::*;
pub use s3lite_batch::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    
}

pub mod iam_store;
pub use iam_store::*;
pub mod iam_object_store;
pub use iam_object_store::*;
pub mod iam_etcd_store;
pub use iam_etcd_store::*;
pub mod iam_revision;
pub use iam_revision::*;
pub mod iam_revision_index;
pub use iam_revision_index::*;
pub mod iam_group_revision;
pub use iam_group_revision::*;
pub mod batch_policy_snapshot;
pub use batch_policy_snapshot::*;
pub mod auth_ports;
pub use auth_ports::*;
pub mod iam_replication_types;
pub use iam_replication_types::*;
pub mod batch_policy_reads;
pub use batch_policy_reads::*;
