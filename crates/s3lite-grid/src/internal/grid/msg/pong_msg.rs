use std::time::SystemTime;
use crate::internal::grid::msg::Op;
use crate::internal::grid::msg::OP_PONG;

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
