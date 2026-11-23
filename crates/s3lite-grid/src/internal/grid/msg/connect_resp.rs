use crate::internal::grid::msg::Op;
use crate::internal::grid::msg::OP_CONNECT_RESPONSE;

#[derive(Clone, Default, Debug)]
pub struct ConnectResp {
    pub id: [u8; 16],
    pub accepted: bool,
    pub rejected_reason: String,
}

impl ConnectResp {
pub fn op(&self) -> Op {
        OP_CONNECT_RESPONSE
    }
}
