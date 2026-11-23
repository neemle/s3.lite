use crate::internal::grid::manager::AuthFn;
use std::time::SystemTime;
use crate::internal::grid::msg::Op;
use crate::internal::grid::msg::OP_CONNECT;

#[derive(Clone, Debug)]
pub struct ConnectReq {
    pub id: [u8; 16],
    pub host: String,
    pub time: SystemTime,
    pub token: String,
}

impl ConnectReq {
// addToken will add the token to the connect request.
    pub(crate) fn add_token(&mut self, fn_: &AuthFn) {
        self.token = fn_();
    }

pub fn op(&self) -> Op {
        OP_CONNECT
    }
}

// Go zero values: time.Time{} -> the unix epoch stand-in (std SystemTime has no Default).
impl Default for ConnectReq {
    fn default() -> Self {
        ConnectReq { id: [0u8; 16], host: String::new(), time: SystemTime::UNIX_EPOCH, token: String::new() }
    }
}
