//! Codecs of the connection handshake messages.
use super::vm;
use crate::prelude::Result;
use crate::internal::grid::{ConnectReq, ConnectResp};

// ---------------------------------------------------------------------------
// connectReq
// ---------------------------------------------------------------------------

impl ConnectReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = bytes;
        output.reserve(self.msgsize());
        // map header, size 4
        // string "ID"
        output.extend_from_slice(&[0x84, 0xa2, 0x49, 0x44]);
        output = vm::append_bytes(output, &self.id[..]);
        // string "Host"
        output.extend_from_slice(&[0xa4, 0x48, 0x6f, 0x73, 0x74]);
        output = vm::append_string(output, &self.host);
        // string "Time"
        output.extend_from_slice(&[0xa4, 0x54, 0x69, 0x6d, 0x65]);
        output = vm::append_time(output, self.time);
        // string "Token"
        output.extend_from_slice(&[0xa5, 0x54, 0x6f, 0x6b, 0x65, 0x6e]);
        output = vm::append_string(output, &self.token);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bytes) = vm::wrap(vm::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = vm::wrap(vm::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match vm::unsafe_string(field) {
                "ID" => {
                    bytes = vm::wrap(vm::read_exact_bytes(bytes, &mut self.id[..]), &["ID"])?;
                }
                "Host" => {
                    let (value, rest) = vm::wrap(vm::read_string_bytes(bytes), &["Host"])?;
                    self.host = value;
                    bytes = rest;
                }
                "Time" => {
                    let (value, rest) = vm::wrap(vm::read_time_bytes(bytes), &["Time"])?;
                    self.time = value;
                    bytes = rest;
                }
                "Token" => {
                    let (value, rest) = vm::wrap(vm::read_string_bytes(bytes), &["Token"])?;
                    self.token = value;
                    bytes = rest;
                }
                _ => {
                    bytes = vm::wrap(vm::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn msgsize(&self) -> usize {
        1 + 3 + vm::ARRAY_HEADER_SIZE + (16 * vm::BYTE_SIZE) + 5 + vm::STRING_PREFIX_SIZE + self.host.len() + 5 + vm::TIME_SIZE + 6 + vm::STRING_PREFIX_SIZE + self.token.len()
    }
}

// ---------------------------------------------------------------------------
// connectResp
// ---------------------------------------------------------------------------

impl ConnectResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = bytes;
        output.reserve(self.msgsize());
        // map header, size 3
        // string "ID"
        output.extend_from_slice(&[0x83, 0xa2, 0x49, 0x44]);
        output = vm::append_bytes(output, &self.id[..]);
        // string "Accepted"
        output.extend_from_slice(&[0xa8, 0x41, 0x63, 0x63, 0x65, 0x70, 0x74, 0x65, 0x64]);
        output = vm::append_bool(output, self.accepted);
        // string "RejectedReason"
        output.extend_from_slice(&[0xae, 0x52, 0x65, 0x6a, 0x65, 0x63, 0x74, 0x65, 0x64, 0x52, 0x65, 0x61, 0x73, 0x6f, 0x6e]);
        output = vm::append_string(output, &self.rejected_reason);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bytes) = vm::wrap(vm::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = vm::wrap(vm::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match vm::unsafe_string(field) {
                "ID" => {
                    bytes = vm::wrap(vm::read_exact_bytes(bytes, &mut self.id[..]), &["ID"])?;
                }
                "Accepted" => {
                    let (value, rest) = vm::wrap(vm::read_bool_bytes(bytes), &["Accepted"])?;
                    self.accepted = value;
                    bytes = rest;
                }
                "RejectedReason" => {
                    let (value, rest) = vm::wrap(vm::read_string_bytes(bytes), &["RejectedReason"])?;
                    self.rejected_reason = value;
                    bytes = rest;
                }
                _ => {
                    bytes = vm::wrap(vm::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn msgsize(&self) -> usize {
        1 + 3 + vm::ARRAY_HEADER_SIZE + (16 * vm::BYTE_SIZE) + 9 + vm::BOOL_SIZE + 15 + vm::STRING_PREFIX_SIZE + self.rejected_reason.len()
    }
}
