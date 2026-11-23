use s3lite_urlkit as url;
use crate::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::set;
use crate::internal::config;
use crate::pkg::ellipses;
use anyhow::anyhow;
use crate::cmd::endpoint::{EndpointCtx, EndpointServerPools, PoolEndpoints, create_pool_endpoints};
use crate::cmd::setup_type::SetupType;
use crate::reloc::layout::{DisksLayout, PoolDisksLayout, ServerCtxt};

// Supported set sizes this is used to find the optimal
// single set size.
pub(crate) static SET_SIZES: [u64; 15] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

// Override set drive count for manual distribution.
pub const ENV_ERASURE_SET_DRIVE_COUNT: &str = "S3LITE_ERASURE_SET_DRIVE_COUNT";
