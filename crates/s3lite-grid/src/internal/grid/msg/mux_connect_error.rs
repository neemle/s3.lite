use crate::internal::grid::msg::Op;
use crate::internal::grid::msg::OP_MUX_CONNECT_ERROR;

#[derive(Clone, Default, Debug)]
pub struct MuxConnectError {
    pub error: String,
}

impl MuxConnectError {
pub fn op(&self) -> Op {
        OP_MUX_CONNECT_ERROR
    }
}
