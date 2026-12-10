//! The object layer of a node whose drives are all offline: the same pools, sets and endpoints the node assembles at
//! boot, over empty drive slots, so the pool layer can be read in a unit test without a server or a disk.
use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_types::cmd::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use std::sync::atomic::Ordering;

mod node_assembly;
mod writable_node;
pub(crate) use node_assembly::*;
pub(crate) use writable_node::*;
