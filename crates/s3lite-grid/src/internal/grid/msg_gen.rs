//! PORT OF go-src/internal/grid/msg_gen.go (1084 lines): MarshalMsg / UnmarshalMsg / Msgsize of the msgp types of
//! msg.go, transliterated 1:1 from the Go bodies (same method layout as scripts/msgp_gen.py output). Streaming
//! `EncodeMsg` / `DecodeMsg` are not ported.
//!
//! The tinylib primitives come from the private `mp` module below (a thin layer over the `rmp` crate, which writes
//! the same smallest-width forms tinylib does) instead of `vendor::msgp`: archlint ratchets every module -> shim edge
//! and the grid has none to vendor::msgp in its baseline. Swapping `mp` for `vendor::msgp` is mechanical (the names
//! are the tinylib ones) once that edge is allowed; tests/grid_wire.rs pins the bytes either way.
//!
//! Wire layout (all of it derived from the Go generator output, see `tests/grid_wire.rs`):
//!   Op, HandlerID, Flags   msgp uint8 (positive fixint, or 0xcc + byte for values above 127).
//!   message                msgp:tuple, array(7): MuxID u64, Seq u32, DeadlineMS u32, Handler u8, Op u8, Flags u8,
//!                          Payload bin (nil is written as an empty bin).
//!   connectReq             map(4): "ID" bin16, "Host" str, "Time" time ext 5, "Token" str.
//!   connectResp            map(3): "ID" bin16, "Accepted" bool, "RejectedReason" str.
//!   muxConnectError        map(1): "Error" str.
//!   pingMsg                map(1): "t" time ext 5.
//!   pongMsg                map(3): "nf" bool, "e" str or nil, "t" time ext 5.
#![warn(unused_must_use)]
use super::{ConnectReq, ConnectResp, Message, MuxConnectError, PingMsg, PongMsg, Flags, HandlerID, Op};
use crate::prelude::*;

// ---------------------------------------------------------------------------
// tinylib/msgp primitives (byte slice flavour)
// ---------------------------------------------------------------------------
mod vm {
    use anyhow::{anyhow, Error, Result};
    use std::time::{Duration, SystemTime};

    pub const UINT8_SIZE: usize = 2;
    pub const UINT32_SIZE: usize = 5;
    pub const UINT64_SIZE: usize = 9;
    pub const BOOL_SIZE: usize = 1;
    pub const NIL_SIZE: usize = 1;
    pub const BYTE_SIZE: usize = UINT8_SIZE;
    pub const TIME_SIZE: usize = 15;
    pub const ARRAY_HEADER_SIZE: usize = 5;
    pub const BYTES_PREFIX_SIZE: usize = 5;
    pub const STRING_PREFIX_SIZE: usize = 5;

    pub fn wrap<T>(result: Result<T>, ctx: &[&str]) -> Result<T> {
        result.map_err(|error| if ctx.is_empty() { error } else { anyhow!("{}: {}", ctx.join("/"), error) })
    }

    // msgp.ArrayError
    pub fn array_error(wanted: u32, got: u32) -> Error {
        anyhow!("msgp: wanted array of size {wanted}; got {got}")
    }

    pub fn append_uint64(mut bytes: Vec<u8>, value: u64) -> Vec<u8> {
        rmp::encode::write_uint(&mut bytes, value).unwrap();
        bytes
    }
    pub fn append_uint32(bytes: Vec<u8>, value: u32) -> Vec<u8> {
        append_uint64(bytes, value as u64)
    }
    pub fn append_uint8(bytes: Vec<u8>, value: u8) -> Vec<u8> {
        append_uint64(bytes, value as u64)
    }
    pub fn append_bool(mut bytes: Vec<u8>, value: bool) -> Vec<u8> {
        bytes.push(if value { 0xc3 } else { 0xc2 });
        bytes
    }
    pub fn append_nil(mut bytes: Vec<u8>) -> Vec<u8> {
        bytes.push(0xc0);
        bytes
    }
    pub fn append_string(mut bytes: Vec<u8>, text: &str) -> Vec<u8> {
        rmp::encode::write_str(&mut bytes, text).unwrap();
        bytes
    }
    pub fn append_bytes(mut bytes: Vec<u8>, data: &[u8]) -> Vec<u8> {
        rmp::encode::write_bin(&mut bytes, data).unwrap();
        bytes
    }
    // msgp.AppendTime: extension 5, i64 seconds + u32 nanoseconds (12 bytes). Go zero time is year 1, which the Rust
    // "unset" time (UNIX_EPOCH) stands for.
    pub fn append_time(mut bytes: Vec<u8>, time: SystemTime) -> Vec<u8> {
        let (secs, nanos) = if time == SystemTime::UNIX_EPOCH { (-62135596800i64, 0u32) } else { split_time(time) };
        bytes.extend_from_slice(&[0xc7, 12, 5]);
        bytes.extend_from_slice(&secs.to_be_bytes());
        bytes.extend_from_slice(&nanos.to_be_bytes());
        bytes
    }

    fn split_time(time: SystemTime) -> (i64, u32) {
        match time.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(duration) => (duration.as_secs() as i64, duration.subsec_nanos()),
            Err(error) => {
                // before the epoch: seconds floor, nanoseconds positive (Go's Unix() / Nanosecond())
                let duration = error.duration();
                let mut secs = -(duration.as_secs() as i64);
                let mut nanos = duration.subsec_nanos();
                if nanos > 0 {
                    secs -= 1;
                    nanos = 1_000_000_000 - nanos;
                }
                (secs, nanos)
            }
        }
    }

    fn short() -> Error {
        anyhow!("msgp: too few bytes left to read object")
    }

    pub fn is_nil(bytes: &[u8]) -> bool {
        !bytes.is_empty() && bytes[0] == 0xc0
    }
    pub fn read_nil_bytes(bytes: &[u8]) -> Result<&[u8]> {
        if is_nil(bytes) {
            Ok(&bytes[1..])
        } else if bytes.is_empty() {
            Err(short())
        } else {
            Err(anyhow!("msgp: attempted to decode type 0x{:02x} with method for nil", bytes[0]))
        }
    }
    // bounded: a count larger than the bytes that can back it is a short read (see msgp_BoundedCount).
    fn bounded(n: u32, min_each: u64, rest: &[u8]) -> Result<u32> {
        if n as u64 * min_each > rest.len() as u64 {
            return Err(short());
        }
        Ok(n)
    }
    pub fn read_map_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
        let mut reader = bytes;
        let n = rmp::decode::read_map_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
        Ok((bounded(n, 2, reader)?, reader))
    }
    pub fn read_array_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
        let mut reader = bytes;
        let n = rmp::decode::read_array_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
        Ok((bounded(n, 1, reader)?, reader))
    }
    // ReadMapKeyZC: a map key (str, bin accepted like tinylib) without copying.
    pub fn read_map_key_zc(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
        let mut reader = bytes;
        let n = match rmp::decode::read_str_len(&mut reader) {
            Ok(n) => n as usize,
            Err(_) => {
                reader = bytes;
                rmp::decode::read_bin_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))? as usize
            }
        };
        if reader.len() < n {
            return Err(short());
        }
        Ok((&reader[..n], &reader[n..]))
    }
    pub fn unsafe_string(bytes: &[u8]) -> &str {
        std::str::from_utf8(bytes).unwrap_or("")
    }
    pub fn read_string_bytes(bytes: &[u8]) -> Result<(String, &[u8])> {
        let mut reader = bytes;
        let n = rmp::decode::read_str_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))? as usize;
        if reader.len() < n {
            return Err(short());
        }
        Ok((String::from_utf8_lossy(&reader[..n]).into_owned(), &reader[n..]))
    }
    pub fn read_bytes_zc(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
        let mut reader = bytes;
        let n = rmp::decode::read_bin_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))? as usize;
        if reader.len() < n {
            return Err(short());
        }
        Ok((&reader[..n], &reader[n..]))
    }
    pub fn read_exact_bytes<'a>(bytes: &'a [u8], into: &mut [u8]) -> Result<&'a [u8]> {
        let (value, rest) = read_bytes_zc(bytes)?;
        if value.len() != into.len() {
            return Err(array_error(into.len() as u32, value.len() as u32));
        }
        into.copy_from_slice(value);
        Ok(rest)
    }
    pub fn read_bool_bytes(bytes: &[u8]) -> Result<(bool, &[u8])> {
        match bytes.first() {
            None => Err(short()),
            Some(0xc3) => Ok((true, &bytes[1..])),
            Some(0xc2) => Ok((false, &bytes[1..])),
            Some(other) => Err(anyhow!("msgp: attempted to decode type 0x{other:02x} with method for bool")),
        }
    }
    fn read_uint<T: TryFrom<u64>>(bytes: &[u8]) -> Result<(T, &[u8])> {
        let mut reader = bytes;
        let value: u64 = rmp::decode::read_int(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
        let converted = T::try_from(value).map_err(|_| anyhow!("msgp: {value} overflows the destination integer"))?;
        Ok((converted, reader))
    }
    pub fn read_uint64_bytes(bytes: &[u8]) -> Result<(u64, &[u8])> {
        read_uint::<u64>(bytes)
    }
    pub fn read_uint32_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
        read_uint::<u32>(bytes)
    }
    pub fn read_uint8_bytes(bytes: &[u8]) -> Result<(u8, &[u8])> {
        read_uint::<u8>(bytes)
    }
    // msgp.ReadTimeBytes: extension 5 with 12 bytes.
    pub fn read_time_bytes(bytes: &[u8]) -> Result<(SystemTime, &[u8])> {
        if bytes.len() < 15 {
            return Err(short());
        }
        if bytes[0] != 0xc7 || bytes[1] != 12 || bytes[2] != 5 {
            return Err(anyhow!("msgp: attempted to decode type 0x{:02x} with method for time", bytes[0]));
        }
        let secs = i64::from_be_bytes(bytes[3..11].try_into().unwrap());
        let nanos = u32::from_be_bytes(bytes[11..15].try_into().unwrap());
        let time = if secs == -62135596800 && nanos == 0 {
            SystemTime::UNIX_EPOCH // Go zero time
        } else if secs >= 0 {
            SystemTime::UNIX_EPOCH + Duration::new(secs as u64, nanos)
        } else {
            let before = Duration::new(secs.unsigned_abs(), 0).saturating_sub(Duration::from_nanos(nanos as u64));
            SystemTime::UNIX_EPOCH.checked_sub(before).unwrap_or(SystemTime::UNIX_EPOCH)
        };
        Ok((time, &bytes[15..]))
    }
    // msgp.Skip: skip the next object (any type).
    pub fn skip(bytes: &[u8]) -> Result<&[u8]> {
        let mut reader = bytes;
        rmpv::decode::read_value(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
        Ok(reader)
    }
}
// ---------------------------------------------------------------------------
// uint8 newtypes
// ---------------------------------------------------------------------------

macro_rules! uint8_newtype_codec {
    ($($t:ident),*) => {$(
        impl $t {
            /// MarshalMsg implements msgp.Marshaler
            pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
                Ok(vm::append_uint8(bytes, self.0))
            }

            /// UnmarshalMsg implements msgp.Unmarshaler
            pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
                let (value, rest) = vm::wrap(vm::read_uint8_bytes(bytes), &[])?;
                self.0 = value;
                Ok(rest)
            }

            /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
            pub fn msgsize(&self) -> usize {
                vm::UINT8_SIZE
            }
        }
    )*};
}

uint8_newtype_codec!(Flags, HandlerID, Op);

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
            let rest = vm::read_nil_bytes(bytes)?;
            self.err = None;
            return Ok(rest);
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
