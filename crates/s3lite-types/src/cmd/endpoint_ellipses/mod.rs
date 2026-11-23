//! PORT OF go-src/cmd/endpoint-ellipses.go (523 lines)

#![warn(unused_must_use)]

mod fmt_size;
mod disks_layout;
mod endpoint_set;
mod constants;
mod ellipses_node;
mod endpoints_list;
mod endpoints_list_ext;
mod pool_args;

pub use fmt_size::get_divisible_size;
pub(crate) use fmt_size::{get_all_sets, get_set_indexes, get_total_sizes, parse_endpoint_set};
pub use disks_layout::{build_disks_layout_from_conf_file, create_server_endpoints, merge_disks_layout_from_args};
pub(crate) use endpoint_set::EndpointSet;
pub(crate) use constants::SET_SIZES;
pub use constants::ENV_ERASURE_SET_DRIVE_COUNT;
pub(crate) use ellipses_node::EllipsesNode;
pub(crate) use endpoints_list::EndpointsList;
pub use endpoints_list_ext::EndpointsListExt;
pub use pool_args::PoolArgs;

use fmt_size::{add_arg_to_endpoints_list, fmt_slice_d, fmt_slice_s};
