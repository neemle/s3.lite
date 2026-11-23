use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;
use crate::internal::grid::msg::op::Op;
use crate::internal::grid::msg::constants::OP_MUX_CONNECT_ERROR;

#[derive(Clone, Default, Debug)]
pub struct MuxConnectError {
    pub error: String,
}

impl MuxConnectError {
pub fn op(&self) -> Op {
        OP_MUX_CONNECT_ERROR
    }
}
