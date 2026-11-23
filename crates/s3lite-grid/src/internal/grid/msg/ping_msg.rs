use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;
use crate::internal::grid::msg::op::Op;
use crate::internal::grid::msg::constants::OP_PING;

#[derive(Clone, Debug)]
pub struct PingMsg {
    pub time: SystemTime,
}

impl PingMsg {
pub fn op(&self) -> Op {
        OP_PING
    }
}

impl Default for PingMsg {
    fn default() -> Self {
        PingMsg { time: SystemTime::UNIX_EPOCH }
    }
}
