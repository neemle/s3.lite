//! Facade over s3lite-rpc-client plus `newLockAPI`, which needs the process-wide local locker (`globalLockServer`,
//! `newLocker`) and therefore stays in the root crate.
#![warn(unused_must_use)]
use s3lite_dsync;

use s3lite_rpc_client::RpcClientHost;
pub use s3lite_rpc_client::cmd::lock_rest_client::*;
