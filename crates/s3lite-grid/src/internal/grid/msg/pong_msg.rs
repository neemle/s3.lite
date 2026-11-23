use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;
use crate::internal::grid::msg::op::Op;
use crate::internal::grid::msg::constants::OP_PONG;

#[derive(Clone, Debug)]
pub struct PongMsg {
    pub not_found: bool,
    pub err: Option<String>,
    pub time: SystemTime,
}

impl PongMsg {
pub fn op(&self) -> Op {
        OP_PONG
    }
}

impl Default for PongMsg {
    fn default() -> Self {
        PongMsg { not_found: false, err: None, time: SystemTime::UNIX_EPOCH }
    }
}
