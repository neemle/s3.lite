use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::cipher::Cipher;
use crate::format::aead::AEAD;

pub(in super::super) struct DecCore {
    pub(crate) cfg_min: u8,
    pub(crate) cfg_max: u8,
    pub(crate) ciphers: Vec<Cipher>,
    pub(crate) key: [u8; 32],
    pub(crate) aeads: [Option<AEAD>; 2],
    pub(crate) seq: u32,
    pub(crate) version: u8,
    pub(crate) ref_nonce: Option<[u8; 12]>,
    pub(crate) saw_package: bool,
    pub(crate) finalized: bool,
    pub(crate) pending: Vec<u8>,
    pub(crate) out: Vec<u8>,
    pub(crate) out_pos: usize,
    pub(crate) input_done: bool,
    pub(crate) failed: bool,
}
