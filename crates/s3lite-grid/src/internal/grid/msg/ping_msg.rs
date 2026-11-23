use std::time::SystemTime;
use crate::internal::grid::msg::Op;
use crate::internal::grid::msg::OP_PING;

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
