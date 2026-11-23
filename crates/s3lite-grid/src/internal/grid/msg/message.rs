use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;
use crate::internal::grid::msg::op::Op;
use crate::internal::grid::msg::handler_id::HandlerID;
use crate::internal::grid::msg::constants::{FLAG_CR_CXXH3, FLAG_PAYLOAD_IS_ZERO, FLAG_SUBROUTE};
use crate::internal::grid::msg::flags::Flags;
use crate::internal::grid::msg::sender::Sender;
use crate::internal::grid::msg::encoded_crc::{check_crc, split_subroute};

// This struct cannot be changed and retain backwards compatibility.
// If changed, endpoint version must be bumped.
//
//msgp:tuple message
#[derive(Clone, Default, Debug)]
pub struct Message {
    pub mux_id: u64,      // Mux to receive message if any.
    pub seq: u32,        // Sequence number.
    pub deadline_ms: u32, // If non-zero, milliseconds until deadline (max 1193h2m47.295s, ~49 days)
    pub handler: HandlerID, // ID of handler if invoking a remote handler.
    pub op: Op,          // Operation. Other fields change based on this value.
    pub flags: Flags,    // Optional flags.
    // Optional payload. None == Go nil slice.
    pub payload: Option<Vec<u8>>,
}

impl Message {
// parse an incoming message.
    pub fn parse<'a>(&mut self, bytes: &'a [u8]) -> Result<(Option<SubHandlerID>, &'a [u8])> {
        let mut sub: Option<SubHandlerID> = None;
        if self.payload.is_none() {
            let mut buffer = get_byte_buffer();
            buffer.truncate(0);
            self.payload = Some(buffer);
        }
        let mut header = self.unmarshal_msg(bytes).map_err(|error| anyhow!("read write: {error}"))?;
        if self.payload.as_ref().map(std::vec::Vec::len).unwrap_or(0) == 0 && self.flags & FLAG_PAYLOAD_IS_ZERO == Flags(0) {
            if let Some(payload) = self.payload.take() {
                put_byte_buffer(payload);
            }
            self.payload = None;
        }
        if self.flags & FLAG_CR_CXXH3 != Flags(0) {
            header = check_crc(bytes, header)?;
        }
        // Extract subroute if any.
        if self.flags & FLAG_SUBROUTE != Flags(0) {
            let (sub_id, rest) = split_subroute(header)?;
            sub = Some(sub_id);
            // Add if more modifications to h is needed
            header = rest;
        }
        Ok((sub, header))
    }

// setZeroPayloadFlag will clear or set the FlagPayloadIsZero if
    // m.Payload is length 0, but not nil.
    pub(crate) fn set_zero_payload_flag(&mut self) {
        self.flags &= !FLAG_PAYLOAD_IS_ZERO;
        if self.payload.as_ref().is_some_and(|payload| payload.is_empty()) {
            self.flags |= FLAG_PAYLOAD_IS_ZERO;
        }
    }
}

impl Sender for Message {
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Message::marshal_msg(self, bytes)
    }
    fn msgsize(&self) -> usize {
        Message::msgsize(self)
    }
    fn op(&self) -> Op {
        self.op
    }
}
