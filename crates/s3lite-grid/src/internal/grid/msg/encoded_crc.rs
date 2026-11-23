use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;
use crate::internal::grid::msg::sender::Sender;

// The encoding of one of the messages of the grid itself (the frame header, a ping, the connect messages): these cannot
// fail to encode, only the payloads of callers can.
pub(crate) fn encoded<S: Sender + ?Sized>(message: &S, buffer: Vec<u8>) -> Vec<u8> {
    message.marshal_msg(buffer).expect("the messages of the grid always marshal")
}

// Verifies the trailing checksum of the message bytes `b` and returns `h` without it.
#[inline]
pub(super) fn check_crc<'a>(bytes: &[u8], header: &'a [u8]) -> Result<&'a [u8]> {
    const HASH_LEN: usize = 4;
    if header.len() < HASH_LEN {
        return Err(anyhow!("want crc len 4, got {}", header.len()));
    }
    let got = xxhash_rust::xxh3::xxh3_64(&bytes[..bytes.len() - HASH_LEN]) as u32;
    let want = u32::from_le_bytes(header[header.len() - HASH_LEN..].try_into().unwrap());
    if got != want {
        return Err(anyhow!("crc mismatch: 0x{want:08x} (given) != 0x{got:08x} (bytes)"));
    }
    Ok(&header[..header.len() - HASH_LEN])
}

// Splits the trailing subroute off `h`.
#[inline]
pub(super) fn split_subroute(header: &[u8]) -> Result<(SubHandlerID, &[u8])> {
    if header.len() < 32 {
        return Err(anyhow!("want subroute len 32, got {}", header.len()));
    }
    let sub_id: [u8; 32] = header[header.len() - 32..].try_into().unwrap();
    Ok((SubHandlerID(sub_id), &header[..header.len() - 32]))
}
