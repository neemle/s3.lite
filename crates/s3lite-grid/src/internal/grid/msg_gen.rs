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
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::{connectReq, connectResp, message, muxConnectError, pingMsg, pongMsg, Flags, HandlerID, Op};
use crate::prelude::*;
use std::time::SystemTime;

// ---------------------------------------------------------------------------
// tinylib/msgp primitives (byte slice flavour)
// ---------------------------------------------------------------------------
mod vm {
    use anyhow::{anyhow, Error, Result};
    use std::time::{Duration, SystemTime};

    pub const Uint8Size: usize = 2;
    pub const Uint32Size: usize = 5;
    pub const Uint64Size: usize = 9;
    pub const BoolSize: usize = 1;
    pub const NilSize: usize = 1;
    pub const ByteSize: usize = Uint8Size;
    pub const TimeSize: usize = 15;
    pub const ArrayHeaderSize: usize = 5;
    pub const BytesPrefixSize: usize = 5;
    pub const StringPrefixSize: usize = 5;

    pub fn Wrap<T>(r: Result<T>, ctx: &[&str]) -> Result<T> {
        r.map_err(|e| if ctx.is_empty() { e } else { anyhow!("{}: {}", ctx.join("/"), e) })
    }

    // msgp.ArrayError
    pub fn ArrayError(wanted: u32, got: u32) -> Error {
        anyhow!("msgp: wanted array of size {wanted}; got {got}")
    }

    pub fn AppendUint64(mut b: Vec<u8>, u: u64) -> Vec<u8> {
        rmp::encode::write_uint(&mut b, u).unwrap();
        b
    }
    pub fn AppendUint32(b: Vec<u8>, u: u32) -> Vec<u8> {
        AppendUint64(b, u as u64)
    }
    pub fn AppendUint8(b: Vec<u8>, u: u8) -> Vec<u8> {
        AppendUint64(b, u as u64)
    }
    pub fn AppendBool(mut b: Vec<u8>, v: bool) -> Vec<u8> {
        b.push(if v { 0xc3 } else { 0xc2 });
        b
    }
    pub fn AppendNil(mut b: Vec<u8>) -> Vec<u8> {
        b.push(0xc0);
        b
    }
    pub fn AppendString(mut b: Vec<u8>, s: &str) -> Vec<u8> {
        rmp::encode::write_str(&mut b, s).unwrap();
        b
    }
    pub fn AppendBytes(mut b: Vec<u8>, s: &[u8]) -> Vec<u8> {
        rmp::encode::write_bin(&mut b, s).unwrap();
        b
    }
    // msgp.AppendTime: extension 5, i64 seconds + u32 nanoseconds (12 bytes). Go zero time is year 1, which the Rust
    // "unset" time (UNIX_EPOCH) stands for.
    pub fn AppendTime(mut b: Vec<u8>, t: SystemTime) -> Vec<u8> {
        let (secs, nanos) = if t == SystemTime::UNIX_EPOCH { (-62135596800i64, 0u32) } else { splitTime(t) };
        b.extend_from_slice(&[0xc7, 12, 5]);
        b.extend_from_slice(&secs.to_be_bytes());
        b.extend_from_slice(&nanos.to_be_bytes());
        b
    }

    fn splitTime(t: SystemTime) -> (i64, u32) {
        match t.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
            Err(e) => {
                // before the epoch: seconds floor, nanoseconds positive (Go's Unix() / Nanosecond())
                let d = e.duration();
                let mut secs = -(d.as_secs() as i64);
                let mut nanos = d.subsec_nanos();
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

    pub fn IsNil(b: &[u8]) -> bool {
        !b.is_empty() && b[0] == 0xc0
    }
    pub fn ReadNilBytes(b: &[u8]) -> Result<&[u8]> {
        if IsNil(b) {
            Ok(&b[1..])
        } else if b.is_empty() {
            Err(short())
        } else {
            Err(anyhow!("msgp: attempted to decode type 0x{:02x} with method for nil", b[0]))
        }
    }
    // bounded: a count larger than the bytes that can back it is a short read (see msgp_BoundedCount).
    fn bounded(n: u32, min_each: u64, rest: &[u8]) -> Result<u32> {
        if n as u64 * min_each > rest.len() as u64 {
            return Err(short());
        }
        Ok(n)
    }
    pub fn ReadMapHeaderBytes(b: &[u8]) -> Result<(u32, &[u8])> {
        let mut rd = b;
        let n = rmp::decode::read_map_len(&mut rd).map_err(|e| anyhow!("msgp: {e}"))?;
        Ok((bounded(n, 2, rd)?, rd))
    }
    pub fn ReadArrayHeaderBytes(b: &[u8]) -> Result<(u32, &[u8])> {
        let mut rd = b;
        let n = rmp::decode::read_array_len(&mut rd).map_err(|e| anyhow!("msgp: {e}"))?;
        Ok((bounded(n, 1, rd)?, rd))
    }
    // ReadMapKeyZC: a map key (str, bin accepted like tinylib) without copying.
    pub fn ReadMapKeyZC(b: &[u8]) -> Result<(&[u8], &[u8])> {
        let mut rd = b;
        let n = match rmp::decode::read_str_len(&mut rd) {
            Ok(n) => n as usize,
            Err(_) => {
                rd = b;
                rmp::decode::read_bin_len(&mut rd).map_err(|e| anyhow!("msgp: {e}"))? as usize
            }
        };
        if rd.len() < n {
            return Err(short());
        }
        Ok((&rd[..n], &rd[n..]))
    }
    pub fn UnsafeString(b: &[u8]) -> &str {
        std::str::from_utf8(b).unwrap_or("")
    }
    pub fn ReadStringBytes(b: &[u8]) -> Result<(String, &[u8])> {
        let mut rd = b;
        let n = rmp::decode::read_str_len(&mut rd).map_err(|e| anyhow!("msgp: {e}"))? as usize;
        if rd.len() < n {
            return Err(short());
        }
        Ok((String::from_utf8_lossy(&rd[..n]).into_owned(), &rd[n..]))
    }
    pub fn ReadBytesZC(b: &[u8]) -> Result<(&[u8], &[u8])> {
        let mut rd = b;
        let n = rmp::decode::read_bin_len(&mut rd).map_err(|e| anyhow!("msgp: {e}"))? as usize;
        if rd.len() < n {
            return Err(short());
        }
        Ok((&rd[..n], &rd[n..]))
    }
    pub fn ReadExactBytes<'a>(b: &'a [u8], into: &mut [u8]) -> Result<&'a [u8]> {
        let (v, rest) = ReadBytesZC(b)?;
        if v.len() != into.len() {
            return Err(ArrayError(into.len() as u32, v.len() as u32));
        }
        into.copy_from_slice(v);
        Ok(rest)
    }
    pub fn ReadBoolBytes(b: &[u8]) -> Result<(bool, &[u8])> {
        match b.first() {
            None => Err(short()),
            Some(0xc3) => Ok((true, &b[1..])),
            Some(0xc2) => Ok((false, &b[1..])),
            Some(o) => Err(anyhow!("msgp: attempted to decode type 0x{o:02x} with method for bool")),
        }
    }
    fn readUint<T: TryFrom<u64>>(b: &[u8]) -> Result<(T, &[u8])> {
        let mut rd = b;
        let v: u64 = rmp::decode::read_int(&mut rd).map_err(|e| anyhow!("msgp: {e}"))?;
        let t = T::try_from(v).map_err(|_| anyhow!("msgp: {v} overflows the destination integer"))?;
        Ok((t, rd))
    }
    pub fn ReadUint64Bytes(b: &[u8]) -> Result<(u64, &[u8])> {
        readUint::<u64>(b)
    }
    pub fn ReadUint32Bytes(b: &[u8]) -> Result<(u32, &[u8])> {
        readUint::<u32>(b)
    }
    pub fn ReadUint8Bytes(b: &[u8]) -> Result<(u8, &[u8])> {
        readUint::<u8>(b)
    }
    // msgp.ReadTimeBytes: extension 5 with 12 bytes.
    pub fn ReadTimeBytes(b: &[u8]) -> Result<(SystemTime, &[u8])> {
        if b.len() < 15 {
            return Err(short());
        }
        if b[0] != 0xc7 || b[1] != 12 || b[2] != 5 {
            return Err(anyhow!("msgp: attempted to decode type 0x{:02x} with method for time", b[0]));
        }
        let secs = i64::from_be_bytes(b[3..11].try_into().unwrap());
        let nanos = u32::from_be_bytes(b[11..15].try_into().unwrap());
        let t = if secs == -62135596800 && nanos == 0 {
            SystemTime::UNIX_EPOCH // Go zero time
        } else if secs >= 0 {
            SystemTime::UNIX_EPOCH + Duration::new(secs as u64, nanos)
        } else {
            let before = Duration::new(secs.unsigned_abs(), 0).saturating_sub(Duration::from_nanos(nanos as u64));
            SystemTime::UNIX_EPOCH.checked_sub(before).unwrap_or(SystemTime::UNIX_EPOCH)
        };
        Ok((t, &b[15..]))
    }
    // msgp.Skip: skip the next object (any type).
    pub fn Skip(b: &[u8]) -> Result<&[u8]> {
        let mut rd = b;
        rmpv::decode::read_value(&mut rd).map_err(|e| anyhow!("msgp: {e}"))?;
        Ok(rd)
    }
}
// ---------------------------------------------------------------------------
// uint8 newtypes
// ---------------------------------------------------------------------------

macro_rules! uint8_newtype_codec {
    ($($t:ident),*) => {$(
        impl $t {
            /// MarshalMsg implements msgp.Marshaler
            pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
                Ok(vm::AppendUint8(b, self.0))
            }

            /// UnmarshalMsg implements msgp.Unmarshaler
            pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
                let (v, rest) = vm::Wrap(vm::ReadUint8Bytes(bts), &[])?;
                self.0 = v;
                Ok(rest)
            }

            /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
            pub fn Msgsize(&self) -> usize {
                vm::Uint8Size
            }
        }
    )*};
}

uint8_newtype_codec!(Flags, HandlerID, Op);

// ---------------------------------------------------------------------------
// connectReq
// ---------------------------------------------------------------------------

impl connectReq {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o.reserve(self.Msgsize());
        // map header, size 4
        // string "ID"
        o.extend_from_slice(&[0x84, 0xa2, 0x49, 0x44]);
        o = vm::AppendBytes(o, &self.ID[..]);
        // string "Host"
        o.extend_from_slice(&[0xa4, 0x48, 0x6f, 0x73, 0x74]);
        o = vm::AppendString(o, &self.Host);
        // string "Time"
        o.extend_from_slice(&[0xa4, 0x54, 0x69, 0x6d, 0x65]);
        o = vm::AppendTime(o, self.Time);
        // string "Token"
        o.extend_from_slice(&[0xa5, 0x54, 0x6f, 0x6b, 0x65, 0x6e]);
        o = vm::AppendString(o, &self.Token);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bts) = vm::Wrap(vm::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = vm::Wrap(vm::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match vm::UnsafeString(field) {
                "ID" => {
                    bts = vm::Wrap(vm::ReadExactBytes(bts, &mut self.ID[..]), &["ID"])?;
                }
                "Host" => {
                    let (v, r) = vm::Wrap(vm::ReadStringBytes(bts), &["Host"])?;
                    self.Host = v;
                    bts = r;
                }
                "Time" => {
                    let (v, r) = vm::Wrap(vm::ReadTimeBytes(bts), &["Time"])?;
                    self.Time = v;
                    bts = r;
                }
                "Token" => {
                    let (v, r) = vm::Wrap(vm::ReadStringBytes(bts), &["Token"])?;
                    self.Token = v;
                    bts = r;
                }
                _ => {
                    bts = vm::Wrap(vm::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn Msgsize(&self) -> usize {
        1 + 3 + vm::ArrayHeaderSize + (16 * vm::ByteSize) + 5 + vm::StringPrefixSize + self.Host.len() + 5 + vm::TimeSize + 6 + vm::StringPrefixSize + self.Token.len()
    }
}

// ---------------------------------------------------------------------------
// connectResp
// ---------------------------------------------------------------------------

impl connectResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o.reserve(self.Msgsize());
        // map header, size 3
        // string "ID"
        o.extend_from_slice(&[0x83, 0xa2, 0x49, 0x44]);
        o = vm::AppendBytes(o, &self.ID[..]);
        // string "Accepted"
        o.extend_from_slice(&[0xa8, 0x41, 0x63, 0x63, 0x65, 0x70, 0x74, 0x65, 0x64]);
        o = vm::AppendBool(o, self.Accepted);
        // string "RejectedReason"
        o.extend_from_slice(&[0xae, 0x52, 0x65, 0x6a, 0x65, 0x63, 0x74, 0x65, 0x64, 0x52, 0x65, 0x61, 0x73, 0x6f, 0x6e]);
        o = vm::AppendString(o, &self.RejectedReason);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bts) = vm::Wrap(vm::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = vm::Wrap(vm::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match vm::UnsafeString(field) {
                "ID" => {
                    bts = vm::Wrap(vm::ReadExactBytes(bts, &mut self.ID[..]), &["ID"])?;
                }
                "Accepted" => {
                    let (v, r) = vm::Wrap(vm::ReadBoolBytes(bts), &["Accepted"])?;
                    self.Accepted = v;
                    bts = r;
                }
                "RejectedReason" => {
                    let (v, r) = vm::Wrap(vm::ReadStringBytes(bts), &["RejectedReason"])?;
                    self.RejectedReason = v;
                    bts = r;
                }
                _ => {
                    bts = vm::Wrap(vm::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn Msgsize(&self) -> usize {
        1 + 3 + vm::ArrayHeaderSize + (16 * vm::ByteSize) + 9 + vm::BoolSize + 15 + vm::StringPrefixSize + self.RejectedReason.len()
    }
}

// ---------------------------------------------------------------------------
// message (msgp:tuple)
// ---------------------------------------------------------------------------

impl message {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o.reserve(self.Msgsize());
        // array header, size 7
        o.push(0x97);
        o = vm::AppendUint64(o, self.MuxID);
        o = vm::AppendUint32(o, self.Seq);
        o = vm::AppendUint32(o, self.DeadlineMS);
        o = vm::AppendUint8(o, self.Handler.0);
        o = vm::AppendUint8(o, self.Op.0);
        o = vm::AppendUint8(o, self.Flags.0);
        o = vm::AppendBytes(o, self.Payload.as_deref().unwrap_or(&[]));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (zb0001, bts) = vm::Wrap(vm::ReadArrayHeaderBytes(bts), &[])?;
        if zb0001 != 7 {
            return Err(vm::ArrayError(7, zb0001));
        }
        let (v, bts) = vm::Wrap(vm::ReadUint64Bytes(bts), &["MuxID"])?;
        self.MuxID = v;
        let (v, bts) = vm::Wrap(vm::ReadUint32Bytes(bts), &["Seq"])?;
        self.Seq = v;
        let (v, bts) = vm::Wrap(vm::ReadUint32Bytes(bts), &["DeadlineMS"])?;
        self.DeadlineMS = v;
        let (v, bts) = vm::Wrap(vm::ReadUint8Bytes(bts), &["Handler"])?;
        self.Handler = HandlerID(v);
        let (v, bts) = vm::Wrap(vm::ReadUint8Bytes(bts), &["Op"])?;
        self.Op = Op(v);
        let (v, bts) = vm::Wrap(vm::ReadUint8Bytes(bts), &["Flags"])?;
        self.Flags = Flags(v);
        // msgp.ReadBytesBytes(bts, z.Payload): the existing payload buffer is reused.
        let (zc, bts) = vm::Wrap(vm::ReadBytesZC(bts), &["Payload"])?;
        let mut p = self.Payload.take().unwrap_or_default();
        p.clear();
        p.extend_from_slice(zc);
        self.Payload = Some(p);
        Ok(bts)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn Msgsize(&self) -> usize {
        1 + vm::Uint64Size + vm::Uint32Size + vm::Uint32Size + vm::Uint8Size + vm::Uint8Size + vm::Uint8Size + vm::BytesPrefixSize + self.Payload.as_ref().map(std::vec::Vec::len).unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// muxConnectError
// ---------------------------------------------------------------------------

impl muxConnectError {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o.reserve(self.Msgsize());
        // map header, size 1
        // string "Error"
        o.extend_from_slice(&[0x81, 0xa5, 0x45, 0x72, 0x72, 0x6f, 0x72]);
        o = vm::AppendString(o, &self.Error);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bts) = vm::Wrap(vm::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = vm::Wrap(vm::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match vm::UnsafeString(field) {
                "Error" => {
                    let (v, r) = vm::Wrap(vm::ReadStringBytes(bts), &["Error"])?;
                    self.Error = v;
                    bts = r;
                }
                _ => {
                    bts = vm::Wrap(vm::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn Msgsize(&self) -> usize {
        1 + 6 + vm::StringPrefixSize + self.Error.len()
    }
}

// ---------------------------------------------------------------------------
// pingMsg
// ---------------------------------------------------------------------------

impl pingMsg {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o.reserve(self.Msgsize());
        // map header, size 1
        // string "t"
        o.extend_from_slice(&[0x81, 0xa1, 0x74]);
        o = vm::AppendTime(o, self.T);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bts) = vm::Wrap(vm::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = vm::Wrap(vm::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match vm::UnsafeString(field) {
                "t" => {
                    let (v, r) = vm::Wrap(vm::ReadTimeBytes(bts), &["T"])?;
                    self.T = v;
                    bts = r;
                }
                _ => {
                    bts = vm::Wrap(vm::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn Msgsize(&self) -> usize {
        1 + 2 + vm::TimeSize
    }
}

// ---------------------------------------------------------------------------
// pongMsg
// ---------------------------------------------------------------------------

impl pongMsg {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o.reserve(self.Msgsize());
        // map header, size 3
        // string "nf"
        o.extend_from_slice(&[0x83, 0xa2, 0x6e, 0x66]);
        o = vm::AppendBool(o, self.NotFound);
        // string "e"
        o.extend_from_slice(&[0xa1, 0x65]);
        match &self.Err {
            None => o = vm::AppendNil(o),
            Some(e) => o = vm::AppendString(o, e),
        }
        // string "t"
        o.extend_from_slice(&[0xa1, 0x74]);
        o = vm::AppendTime(o, self.T);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (mut zb0001, mut bts) = vm::Wrap(vm::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = vm::Wrap(vm::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match vm::UnsafeString(field) {
                "nf" => {
                    let (v, r) = vm::Wrap(vm::ReadBoolBytes(bts), &["NotFound"])?;
                    self.NotFound = v;
                    bts = r;
                }
                "e" => {
                    bts = self.unmarshalErr(bts)?;
                }
                "t" => {
                    let (v, r) = vm::Wrap(vm::ReadTimeBytes(bts), &["T"])?;
                    self.T = v;
                    bts = r;
                }
                _ => {
                    bts = vm::Wrap(vm::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }

    // The optional "e" field: nil clears the error.
    fn unmarshalErr<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        if vm::IsNil(bts) {
            let rest = vm::ReadNilBytes(bts)?;
            self.Err = None;
            return Ok(rest);
        }
        let (v, r) = vm::Wrap(vm::ReadStringBytes(bts), &["Err"])?;
        self.Err = Some(v);
        Ok(r)
    }

    /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
    pub fn Msgsize(&self) -> usize {
        let mut s = 1 + 3 + vm::BoolSize + 2;
        match &self.Err {
            None => s += vm::NilSize,
            Some(e) => s += vm::StringPrefixSize + e.len(),
        }
        s += 2 + vm::TimeSize;
        s
    }
}
