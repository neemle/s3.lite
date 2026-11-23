//! Codecs of the mux connect error and of the ping / pong messages.
use super::vm;
use crate::prelude::Result;
use crate::internal::grid::{MuxConnectError, PingMsg, PongMsg};

// ---------------------------------------------------------------------------
// muxConnectError
// ---------------------------------------------------------------------------

impl MuxConnectError {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = bytes;
        output.reserve(self.msgsize());
        // map header, size 1
        // string "Error"
        output.extend_from_slice(&[0x81, 0xa5, 0x45, 0x72, 0x72, 0x6f, 0x72]);
        output = vm::append_string(output, &self.error);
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
                "Error" => {
                    let (value, rest) = vm::wrap(vm::read_string_bytes(bytes), &["Error"])?;
                    self.error = value;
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
        1 + 6 + vm::STRING_PREFIX_SIZE + self.error.len()
    }
}

// ---------------------------------------------------------------------------
// pingMsg
// ---------------------------------------------------------------------------

impl PingMsg {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = bytes;
        output.reserve(self.msgsize());
        // map header, size 1
        // string "t"
        output.extend_from_slice(&[0x81, 0xa1, 0x74]);
        output = vm::append_time(output, self.time);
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
                "t" => {
                    let (value, rest) = vm::wrap(vm::read_time_bytes(bytes), &["T"])?;
                    self.time = value;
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
        1 + 2 + vm::TIME_SIZE
    }
}

// ---------------------------------------------------------------------------
// pongMsg
// ---------------------------------------------------------------------------

impl PongMsg {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = bytes;
        output.reserve(self.msgsize());
        // map header, size 3
        // string "nf"
        output.extend_from_slice(&[0x83, 0xa2, 0x6e, 0x66]);
        output = vm::append_bool(output, self.not_found);
        // string "e"
        output.extend_from_slice(&[0xa1, 0x65]);
        match &self.err {
            None => output = vm::append_nil(output),
            Some(text) => output = vm::append_string(output, text),
        }
        // string "t"
        output.extend_from_slice(&[0xa1, 0x74]);
        output = vm::append_time(output, self.time);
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
                "nf" => {
                    let (value, rest) = vm::wrap(vm::read_bool_bytes(bytes), &["NotFound"])?;
                    self.not_found = value;
                    bytes = rest;
                }
                "e" => {
                    bytes = self.unmarshal_err(bytes)?;
                }
                "t" => {
                    let (value, rest) = vm::wrap(vm::read_time_bytes(bytes), &["T"])?;
                    self.time = value;
                    bytes = rest;
                }
                _ => {
                    bytes = vm::wrap(vm::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }

    // The optional "e" field: nil clears the error.
    fn unmarshal_err<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        if vm::is_nil(bytes) {
            self.err = None;
            return Ok(&bytes[1..]);
        }
        let (value, rest) = vm::wrap(vm::read_string_bytes(bytes), &["Err"])?;
        self.err = Some(value);
        Ok(rest)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn msgsize(&self) -> usize {
        let mut size = 1 + 3 + vm::BOOL_SIZE + 2;
        match &self.err {
            None => size += vm::NIL_SIZE,
            Some(text) => size += vm::STRING_PREFIX_SIZE + text.len(),
        }
        size += 2 + vm::TIME_SIZE;
        size
    }
}
