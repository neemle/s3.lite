//! gob: the Go `encoding/gob` wire subset of the peer REST results (owner: the inter-node client, `s3lite-rpc-client`).
//!
//! The real gob wire format is implemented for the types of `gobwire` only: the peer REST results that Go nodes
//! read and write (speedtest, netperf, replication MRF, profiling data). Every other value is exchanged between
//! s3.lite peers only, with a self-consistent framing: a 4 byte big endian length followed by the named-field
//! MessagePack encoding (rmp-serde). That framing is NOT wire compatible with Go's encoding/gob.
//!
//! Call-site conflict: Go's `dec.Decode(&v)` appears both as `Decode::<T>()` and
//! `Decode(&mut v)`. `Decode<T>() -> Result<T>` is the primary form; `DecodeInto(&mut v)`
//! is the out-parameter form.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use anyhow::{anyhow, Error, Result};
use std::collections::HashMap;
mod wire;
use wire::{decode_value, encode_value, Decoder as GoDecoder, Encoder as GoEncoder};
use serde::de::DeserializeOwned;
use std::io::Read;

const maxFrame: usize = 1 << 30;

/// An Encoder manages the transmission of type and data information to the other side of a connection.
/// The types of `vendor::gobwire` (the peer REST results exchanged with Go nodes) are written in the real gob format.
pub struct Encoder<W: std::io::Write> {
    w: W,
    go: GoEncoder,
}

/// NewEncoder returns a new encoder that will transmit on the writer.
pub fn NewEncoder<W: std::io::Write>(w: W) -> Encoder<W> {
    Encoder { w, go: GoEncoder::new() }
}

impl<W: std::io::Write> Encoder<W> {
    /// Encode transmits the data item represented by the argument.
    pub fn Encode<T: serde::Serialize + ?Sized>(&mut self, v: &T) -> Result<()> {
        if let Some(bytes) = encode_value(&mut self.go, v) {
            return Ok(self.w.write_all(&bytes?)?);
        }
        let body = rmp_serde::to_vec_named(v).map_err(|e| anyhow!("gob: encode: {e}"))?;
        if body.len() > maxFrame {
            return Err(anyhow!("gob: encoded message too large"));
        }
        let mut frame = Vec::with_capacity(body.len() + 4);
        frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
        frame.extend_from_slice(&body);
        Ok(self.w.write_all(&frame)?)
    }

    /// EncodeValue is Encode.
    pub fn EncodeValue<T: serde::Serialize + ?Sized>(&mut self, v: &T) -> Result<()> {
        self.Encode(v)
    }
}

/// A Decoder manages the receipt of type and data information read from the remote side of a connection.
pub struct Decoder<R: Read> {
    r: R,
    go: GoDecoder,
}

/// NewDecoder returns a new decoder that reads from the reader.
pub fn NewDecoder<R: Read>(r: R) -> Decoder<R> {
    Decoder { r, go: GoDecoder::new() }
}

/// The end of the input after `got` bytes of a frame header: a clean EOF between frames, else an unexpected one.
fn eof_after(got: usize) -> Error {
    if got == 0 { anyhow!("EOF") } else { anyhow!("unexpected EOF") }
}

impl<R: Read> Decoder<R> {
    fn read_frame(&mut self) -> Result<Vec<u8>> {
        let mut hdr = [0u8; 4];
        let mut got = 0;
        while got < 4 {
            let n = self.r.read(&mut hdr[got..])?;
            if n == 0 {
                return Err(eof_after(got));
            }
            got += n;
        }
        let l = u32::from_be_bytes(hdr) as usize;
        if l > maxFrame {
            return Err(anyhow!("gob: message too large"));
        }
        // `l` is the sender's claim (up to maxFrame): the buffer grows only as bytes arrive
        s3lite_rt::bounded::read_exact_vec(&mut self.r, l).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                anyhow!("unexpected EOF")
            } else {
                Error::from(e)
            }
        })
    }

    /// Decode reads the next value from the input stream (T is inferred from the call site).
    pub fn Decode<T: DeserializeOwned>(&mut self) -> Result<T> {
        if let Some(v) = decode_value::<T, R>(&mut self.go, &mut self.r) {
            return v;
        }
        let body = self.read_frame()?;
        rmp_serde::from_slice::<T>(&body).map_err(|e| anyhow!("gob: decode: {e}"))
    }

    /// DecodeInto reads the next value from the input stream and stores it in v.
    pub fn DecodeInto<T: DeserializeOwned>(&mut self, v: &mut T) -> Result<()> {
        *v = self.Decode::<T>()?;
        Ok(())
    }

    /// DecodeValue is DecodeInto.
    pub fn DecodeValue<T: DeserializeOwned>(&mut self, v: &mut T) -> Result<()> {
        self.DecodeInto(v)
    }
}

/// Register records a type, identified by a value for that type, under its internal type name (no-op here).
pub fn Register<T>(_value: T) {}

/// RegisterName is Register with an explicit name (no-op here).
pub fn RegisterName<T>(_name: &str, _value: T) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut e = NewEncoder(&mut buf);
            e.Encode(&HashMap::from([("a".to_string(), vec![1u8, 2])])).unwrap();
            e.Encode(&HashMap::from([("b".to_string(), vec![3u8])])).unwrap();
        }
        let mut d = NewDecoder(std::io::Cursor::new(buf));
        let m: HashMap<String, Vec<u8>> = d.Decode().unwrap();
        assert_eq!(m["a"], vec![1, 2]);
        let m: HashMap<String, Vec<u8>> = d.Decode().unwrap();
        assert_eq!(m["b"], vec![3]);
        assert!(d.Decode::<HashMap<String, Vec<u8>>>().is_err());
    }
}
