use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::collections::VecDeque;
use std::io::{Read, Write};
use tokio::io::{AsyncRead, AsyncWrite};
use crate::adapters::{Core, DareReader, DareWriter};
use crate::format::{
    AEAD, Cipher, Config, DecCore, ERR_INVALID_KEY_SIZE, EncCore, NOT_AUTHENTIC, SioError,
    TAG_SIZE, io_err,
};
use crate::api::from_dare::FromDare;
use crate::api::dst_buffer::DstBuffer;

// ---------------------------------------------------------------------------------------------
// Public API

/// EncryptReader wraps the given src and returns an io.Reader which encrypts the data read from src
/// and returns the encrypted data. The config's Key must be 32 bytes long.
pub fn encrypt_reader<R, O: FromDare<DareReader<R>>>(source: R, config: Config) -> Result<O> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareReader::new(source, Core::Enc(core))))
}

/// DecryptReader wraps the given src and returns an io.Reader which decrypts the data read from src
/// and returns the decrypted data.
pub fn decrypt_reader<R, O: FromDare<DareReader<R>>>(source: R, config: Config) -> Result<O> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareReader::new(source, Core::Dec(core))))
}

/// DecryptWriter wraps the given dst and returns an `AsyncWrite` which decrypts the data written to it
/// and writes the decrypted data to dst. The writer must be shut down to verify the stream is complete.
pub fn decrypt_writer<W, O: FromDare<DareWriter<W>>>(destination: W, config: Config) -> Result<O> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    Ok(O::from_dare(DareWriter::new(destination, Core::Dec(core))))
}

pub(in super::super) fn copy_through<R: Read, W: Write>(destination: &mut W, source: &mut R, core: Core) -> Result<u64> {
    let mut reader = DareReader::new(source, core);
    let mut total: u64 = 0;
    let mut buffer = vec![0u8; 32 * 1024];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        destination.write_all(&buffer[..n])?;
        total += n as u64;
    }
    Ok(total)
}

/// Encrypt reads from src until it encounters an io.EOF and encrypts all received data.
/// The encrypted data is written to dst. It returns the number of bytes written to dst.
pub fn encrypt<W: Write, R: Read>(destination: &mut W, source: &mut R, config: Config) -> Result<u64> {
    let core = EncCore::new(&config).map_err(anyhow::Error::new)?;
    copy_through(destination, source, Core::Enc(core))
}

/// Decrypt reads from src until it encounters an io.EOF and decrypts all received data.
/// The decrypted data is written to dst. It returns the number of bytes written to dst.
pub fn decrypt<W: Write, R: Read>(destination: &mut W, source: &mut R, config: Config) -> Result<u64> {
    let core = DecCore::new(&config).map_err(anyhow::Error::new)?;
    copy_through(destination, source, Core::Dec(core))
}

/// DecryptBuffer decrypts src and appends the plaintext to dst, returning the extended dst.
pub fn decrypt_buffer<D: DstBuffer, S: AsRef<[u8]>>(destination: D, source: S, config: Config) -> Result<Vec<u8>> {
    let mut out = destination.into_dst();
    let mut input = std::io::Cursor::new(source.as_ref());
    decrypt(&mut out, &mut input, config)?;
    Ok(out)
}

/// The stream nonce (8 bytes) and the base associated data (`flag || tag`) of a STREAM: seqnum 0 authenticates the user
/// supplied associated data, the sealed empty message is the 16 byte tag.
pub(super) fn stream_header(aead: &AEAD, nonce: &[u8], ad: Option<&[u8]>) -> ([u8; 8], Vec<u8>) {
    let mut n = [0u8; 8];
    let length = std::cmp::min(8, nonce.len());
    n[..length].copy_from_slice(&nonce[..length]);
    let mut n0 = [0u8; 12];
    n0[..8].copy_from_slice(&n);
    let tag = aead.seal(&n0, ad.unwrap_or(&[]), &[]);
    let mut ad_base = vec![0x00u8];
    ad_base.extend_from_slice(&tag);
    (n, ad_base)
}
