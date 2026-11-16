//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

use crate::env::{internodeTransport, RpcClientHost};
use crate::logging::{bugLogIf, peersLogIf};
use s3lite_ports::cmd::*;
use s3lite_ports::ports::storage::*;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, readers::*,
    replication::*, reserved::*, usage::*, usage_cache::*, xl_consts::*,
};
use s3lite_rpc_proto::cmd::*;
use s3lite_gostd::vendor::msgp;
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;

pub mod lock_rest_client;
pub mod peer_rest_client;
pub mod peer_s3_client;
pub mod storage_rest_client;

pub use lock_rest_client::*;
pub use peer_rest_client::*;
pub use peer_s3_client::*;
pub use storage_rest_client::*;
