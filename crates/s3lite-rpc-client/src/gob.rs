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
#![warn(unused_must_use)]
use anyhow::{anyhow, Error, Result};
mod wire;
#[cfg(test)]
#[path = "gob_tests.rs"]
mod tests;
use wire::{decode_value, encode_value, Decoder as WireDecoder, Encoder as WireEncoder};
use serde::de::DeserializeOwned;
use std::io::Read;

const MAX_FRAME: usize = 1 << 30;

/// An Encoder manages the transmission of type and data information to the other side of a connection.
/// The types of `vendor::gobwire` (the peer REST results exchanged with Go nodes) are written in the real gob format.
pub struct Encoder<W: std::io::Write> {
    w: W,
    codec: WireEncoder,
    max_frame: usize,
}

/// NewEncoder returns a new encoder that will transmit on the writer.
pub fn new_encoder<W: std::io::Write>(writer: W) -> Encoder<W> {
    Encoder { w: writer, codec: WireEncoder::new(), max_frame: MAX_FRAME }
}

impl<W: std::io::Write> Encoder<W> {
    /// The encoder refuses the frames of the other types above `max_frame` bytes (a test makes the limit small).
    pub fn with_max_frame(mut self, max_frame: usize) -> Self {
        self.max_frame = max_frame;
        self
    }

    /// Encode transmits the data item represented by the argument.
    pub fn encode_value<T: serde::Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        // (only the thin part is generic)
        let native = encode_value(&mut self.codec, value);
        write_value(&mut self.w, self.max_frame, native, &|| rmp_serde::to_vec_named(value).map_err(|error| anyhow!("gob: encode: {error}")))
    }
}

/// Writes the gob bytes of a value of the Go types, or the length-prefixed MessagePack body of any other value.
fn write_value(writer: &mut dyn std::io::Write, max_frame: usize, native: Option<Result<Vec<u8>>>, framed: &dyn Fn() -> Result<Vec<u8>>) -> Result<()> {
    let bytes = match native {
        Some(bytes) => bytes,
        None => framed().and_then(|body| frame_of(&body, max_frame)),
    };
    bytes.and_then(|bytes| writer.write_all(&bytes).map_err(Error::from))
}

fn frame_of(body: &[u8], max_frame: usize) -> Result<Vec<u8>> {
    if body.len() > max_frame {
        return Err(anyhow!("gob: encoded message too large"));
    }
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(body);
    Ok(frame)
}

/// A Decoder manages the receipt of type and data information read from the remote side of a connection.
pub struct Decoder<R: Read> {
    reader: R,
    codec: WireDecoder,
    max_frame: usize,
}

/// NewDecoder returns a new decoder that reads from the reader.
pub fn new_decoder<R: Read>(reader: R) -> Decoder<R> {
    Decoder { reader, codec: WireDecoder::new(), max_frame: MAX_FRAME }
}

/// The end of the input after `got` bytes of a frame header: a clean EOF between frames, else an unexpected one.
fn eof_after(got: usize) -> Error {
    if got == 0 { anyhow!("EOF") } else { anyhow!("unexpected EOF") }
}

fn read_frame(reader: &mut dyn Read, max_frame: usize) -> Result<Vec<u8>> {
    let mut hdr = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        let n = reader.read(&mut hdr[got..])?;
        if n == 0 {
            return Err(eof_after(got));
        }
        got += n;
    }
    let length = u32::from_be_bytes(hdr) as usize;
    if length > max_frame {
        return Err(anyhow!("gob: message too large"));
    }
    // `l` is the sender's claim (up to maxFrame): the buffer grows only as bytes arrive
    s3lite_rt::bounded::read_exact_vec(reader, length).map_err(|error| {
        if error.kind() == std::io::ErrorKind::UnexpectedEof {
            anyhow!("unexpected EOF")
        } else {
            Error::from(error)
        }
    })
}

impl<R: Read> Decoder<R> {
    /// The decoder refuses the frames of the other types above `max_frame` bytes (a test makes the limit small).
    pub fn with_max_frame(mut self, max_frame: usize) -> Self {
        self.max_frame = max_frame;
        self
    }

    /// Decode reads the next value from the input stream (T is inferred from the call site).
    pub fn decode_value<T: DeserializeOwned>(&mut self) -> Result<T> {
        // (only the thin part is generic; the Go types answer from their own decoder, every other type from a frame)
        let (reader, max_frame) = (&mut self.reader, self.max_frame);
        decode_value::<T>(&mut self.codec, &mut *reader).unwrap_or_else(|| read_frame(reader, max_frame).and_then(|body| rmp_serde::from_slice::<T>(&body).map_err(|error| anyhow!("gob: decode: {error}"))))
    }
}
