//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan).
#![warn(unused_must_use)]

use crate::env::{internode_transport, RpcClientHost};
use crate::logging::{bug_log_if, peers_log_if};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_kernel::domain::kernel::pathjoin::path_join;

pub mod lock_rest_client;
pub mod peer_rest_client;
pub mod peer_s3_client;
pub mod storage_rest_client;

pub use lock_rest_client::*;
pub use peer_rest_client::*;
pub use peer_s3_client::*;
pub use storage_rest_client::*;
