use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;
use crate::internal::grid::msg::op::Op;

// msgp.MarshalSizer + Op()
pub trait Sender: Send + Sync {
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>>;
    fn msgsize(&self) -> usize;
    fn op(&self) -> Op;
}
