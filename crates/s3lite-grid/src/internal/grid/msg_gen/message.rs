//! Codec of the grid message (msgp:tuple).
use super::vm;
use crate::prelude::Result;
use crate::internal::grid::{Flags, HandlerID, Message, Op};

// ---------------------------------------------------------------------------
// message (msgp:tuple)
// ---------------------------------------------------------------------------

impl Message {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = bytes;
        output.reserve(self.msgsize());
        // array header, size 7
        output.push(0x97);
        output = vm::append_uint64(output, self.mux_id);
        output = vm::append_uint32(output, self.seq);
        output = vm::append_uint32(output, self.deadline_ms);
        output = vm::append_uint8(output, self.handler.0);
        output = vm::append_uint8(output, self.op.0);
        output = vm::append_uint8(output, self.flags.0);
        output = vm::append_bytes(output, self.payload.as_deref().unwrap_or(&[]));
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (zb0001, bytes) = vm::wrap(vm::read_array_header_bytes(bytes), &[])?;
        if zb0001 != 7 {
            return Err(vm::array_error(7, zb0001));
        }
        let (value, bytes) = vm::wrap(vm::read_uint64_bytes(bytes), &["MuxID"])?;
        self.mux_id = value;
        let (value, bytes) = vm::wrap(vm::read_uint32_bytes(bytes), &["Seq"])?;
        self.seq = value;
        let (value, bytes) = vm::wrap(vm::read_uint32_bytes(bytes), &["DeadlineMS"])?;
        self.deadline_ms = value;
        let (value, bytes) = vm::wrap(vm::read_uint8_bytes(bytes), &["Handler"])?;
        self.handler = HandlerID(value);
        let (value, bytes) = vm::wrap(vm::read_uint8_bytes(bytes), &["Op"])?;
        self.op = Op(value);
        let (value, bytes) = vm::wrap(vm::read_uint8_bytes(bytes), &["Flags"])?;
        self.flags = Flags(value);
        // msgp.ReadBytesBytes(bts, z.Payload): the existing payload buffer is reused.
        let (zc, bytes) = vm::wrap(vm::read_bytes_zc(bytes), &["Payload"])?;
        let mut payload = self.payload.take().unwrap_or_default();
        payload.clear();
        payload.extend_from_slice(zc);
        self.payload = Some(payload);
        Ok(bytes)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn msgsize(&self) -> usize {
        1 + vm::UINT64_SIZE + vm::UINT32_SIZE + vm::UINT32_SIZE + vm::UINT8_SIZE + vm::UINT8_SIZE + vm::UINT8_SIZE + vm::BYTES_PREFIX_SIZE + self.payload.as_ref().map(std::vec::Vec::len).unwrap_or(0)
    }
}
