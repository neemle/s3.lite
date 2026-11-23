use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_api::internal::dsync::{LockArgs, LockResp};
use s3lite_api::internal::grid::{Array, Bytes, MSS, RoundTripper};

pub(super) type Check = fn(&[u8]) -> Result<(), String>;
