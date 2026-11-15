#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
//! madmin-go v3 `estream` package: encrypted multi-stream container used by the admin "inspect" API.
//!
//! The container holds named streams, each encrypted with a per-stream key; stream keys are
//! wrapped for one or more RSA public keys (`AddKeyEncrypted`). Errors can be embedded with `AddError`.
//!
//! NOT IMPLEMENTED: every write operation returns an error. TODO(port): implement the wire format (msgpack block framing, RSA-OAEP key wrapping, XChaCha20-Poly1305
//! stream encryption). The API below is what `admin_handlers.rs` (InspectDataHandler) needs.
use crate::prelude::*;

/// Wire format version written at the start of a stream.
pub const Version: u8 = 2;

/// Block types of the container.
pub const blockPlainKey: u8 = 1;
pub const blockEncryptedKey: u8 = 2;
pub const blockPlainStream: u8 = 3;
pub const blockEncStream: u8 = 4;
pub const blockEOS: u8 = 5;
pub const blockEOF: u8 = 6;
pub const blockError: u8 = 7;

// estreamNotImplemented - the wire format of madmin-go/estream is not reproduced here: emitting a container that
// `mc support inspect` / the inspect decryptor cannot read would be worse than failing, so every write operation
// reports this error (the InspectData admin API then fails cleanly instead of panicking).
fn estreamNotImplemented(op: &str) -> Error {
    anyhow!("estream: {} is not implemented: the madmin-go estream container format (msgpack framing + RSA-OAEP key wrapping + XChaCha20-Poly1305 streams) is not available in this build", op)
}

/// Writer provides a stream writer.
/// Streams can be added with `AddKeyEncrypted`, `AddEncryptedStream` and `AddError`.
pub struct Writer {
    inner: Arc<parking_lot::Mutex<WriterInner>>,
}

struct WriterInner {
    out: Option<Box<dyn std::io::Write + Send>>,
    key: Option<[u8; 32]>,
    wroteHeader: bool,
    closed: bool,
}

/// EncryptedStream is a stream whose content is encrypted with the writer's stream key.
/// It can be cloned; all clones write to the same stream.
#[derive(Clone)]
pub struct EncryptedStream {
    inner: Arc<parking_lot::Mutex<EncStreamInner>>,
}

struct EncStreamInner {
    writer: Arc<parking_lot::Mutex<WriterInner>>,
    name: String,
    extra: Vec<u8>,
    closed: bool,
}

/// NewWriter will create a stream writer.
/// The returned writer will write to out.
/// You must call Close on the writer to finish the stream.
/// (`out` is `io.Writer` in Go: pass anything that implements `std::io::Write + Send`).
pub fn NewWriter<W>(out: W) -> Writer {
    // TODO(port): callers pass `&mut dyn xhttp::ResponseWriter`, which is not `Write + Send + 'static`;
    // keep the sink around once the wire format is implemented.
    Writer {
        inner: Arc::new(parking_lot::Mutex::new(WriterInner { out: None, key: None, wroteHeader: false, closed: false })),
    }
}

impl Writer {
    /// AddKeyEncrypted will create a new encryption key and add it to the stream, encrypted with the public key.
    /// All streams added afterwards are encrypted with this key.
    pub fn AddKeyEncrypted(&mut self, publicKey: &rsa::RsaPublicKey) -> Result<()> {
        // TODO(port): generate 32 byte key, RSA-OAEP(SHA-512) wrap with publicKey, emit blockEncryptedKey.
        Err(estreamNotImplemented("AddKeyEncrypted"))
    }

    /// AddEncryptedStream will create a new encrypted stream.
    /// Data written to the returned stream is encrypted with the current key.
    /// `extra` is optional metadata stored alongside the stream header.
    pub fn AddEncryptedStream(&mut self, name: &str, extra: Option<&[u8]>) -> Result<EncryptedStream> {
        // TODO(port): emit blockEncStream header (name, extra), return the chunked encrypting writer.
        Err(estreamNotImplemented("AddEncryptedStream"))
    }

    /// AddError will indicate the writer encountered an error and the receiver should abort the stream.
    pub fn AddError(&mut self, msg: &str) -> Result<()> {
        // TODO(port): emit blockError with msg.
        Err(estreamNotImplemented("AddError"))
    }

    /// Close will flush and close the stream (writes the EOF block).
    pub fn Close(&mut self) -> Result<()> {
        // TODO(port): emit blockEOF and flush.
        Err(estreamNotImplemented("Close"))
    }
}

impl EncryptedStream {
    /// Write data to the stream (encrypted).
    pub fn Write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        // TODO(port): buffer into 1MiB chunks, seal with XChaCha20-Poly1305, frame as blockEncStream payload.
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, estreamNotImplemented("EncryptedStream::Write").to_string()))
    }

    /// Close will flush the pending data and end the stream (writes blockEOS).
    pub fn Close(&mut self) -> Result<()> {
        // TODO(port): flush last chunk and emit blockEOS.
        Err(estreamNotImplemented("EncryptedStream::Close"))
    }
}

impl std::io::Write for EncryptedStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.Write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "estream_tests.rs"]
mod tests;
