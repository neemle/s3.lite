//! PORT OF go-src/internal/grid/msg.go (308 lines)

#![warn(unused_must_use)]

macro_rules! impl_receiver_sender {
    ($($t:ty),*) => {$(
        impl Receiver for $t {
            fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> { <$t>::unmarshal_msg(self, bytes) }
            fn op(&self) -> Op { <$t>::op(self) }
        }
        impl Sender for $t {
            fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> { <$t>::marshal_msg(self, bytes) }
            fn msgsize(&self) -> usize { <$t>::msgsize(self) }
            fn op(&self) -> Op { <$t>::op(self) }
        }
    )*};
}

mod op;
mod handler_id;
mod constants;
mod message;
mod flags;
mod receiver;
mod sender;
mod encoded_crc;
mod connect_req;
mod connect_resp;
mod mux_connect_error;
mod pong_msg;
mod ping_msg;

pub use op::Op;
pub use handler_id::HandlerID;
pub use constants::{
    FLAG_CR_CXXH3, FLAG_EOF, FLAG_PAYLOAD_IS_ERR, FLAG_PAYLOAD_IS_ZERO, FLAG_STATELESS,
    FLAG_SUBROUTE, OP_ACK_MUX, OP_CONNECT, OP_CONNECT_MUX, OP_CONNECT_RESPONSE, OP_DISCONNECT,
    OP_DISCONNECT_CLIENT_MUX, OP_DISCONNECT_SERVER_MUX, OP_MERGED, OP_MUX_CLIENT_MSG,
    OP_MUX_CONNECT_ERROR, OP_MUX_SERVER_MSG, OP_PING, OP_PONG, OP_REQUEST, OP_RESPONSE,
    OP_UNBLOCK_CL_MUX, OP_UNBLOCK_SRV_MUX,
};
pub use message::Message;
pub use flags::Flags;
pub use receiver::Receiver;
pub use sender::Sender;
pub(crate) use encoded_crc::encoded;
pub use connect_req::ConnectReq;
pub use connect_resp::ConnectResp;
pub use mux_connect_error::MuxConnectError;
pub use pong_msg::PongMsg;
pub use ping_msg::PingMsg;

use encoded_crc::{check_crc, split_subroute};

use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;

impl_receiver_sender!(ConnectReq, ConnectResp, MuxConnectError, PongMsg, PingMsg);
