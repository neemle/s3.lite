use crate::prelude::Result;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use crate::format::constants::{FINAL_FLAG, HEADER_SIZE, MAX_PAYLOAD_SIZE, VERSION20};
use crate::format::sio_error::SioError;
use crate::format::config::Config;
use crate::format::cipher::Cipher;
use crate::format::aead::AEAD;

// ---------------------------------------------------------------------------------------------
// Transform cores (IO-agnostic state machines)

pub(in super::super) struct EncCore {
    pub(super) aead: AEAD,
    pub(super) cipher: Cipher,
    pub(super) version: u8,
    pub(super) seq: u32,
    pub(super) rand: [u8; 12], // V10 uses the first 8 bytes, V20 all 12 (the top bit of byte 0 is the final flag)
    pub(super) pending: Vec<u8>,
    pub(super) out: Vec<u8>,
    pub(super) out_pos: usize,
    pub(super) input_done: bool,
}

impl EncCore {
pub(crate) fn new(cfg: &Config) -> std::result::Result<EncCore, SioError> {
        let settings = cfg.settings()?;
        let version = settings.max_version;
        let cipher = settings.ciphers[0];
        let aead = AEAD::new(cipher, &settings.key);
        let mut rand = [0u8; 12];
        match cfg.nonce {
            Some(n) => rand = n,
            None => {
                use rand::Rng;
                rand::rng().fill_bytes(&mut rand);
            }
        }
        Ok(EncCore { aead, cipher, version, seq: cfg.sequence_number, rand, pending: Vec::new(), out: Vec::new(), out_pos: 0, input_done: false })
    }

pub(super) fn seal(&mut self, payload: &[u8], last: bool) {
        let mut header = [0u8; HEADER_SIZE];
        header[0] = self.version;
        header[1] = self.cipher.id();
        header[2..4].copy_from_slice(&((payload.len() - 1) as u16).to_le_bytes());
        let mut nonce = [0u8; 12];
        if self.version == VERSION20 {
            // DARE 2.0 (sio dare.go authEncV20): header[4..16] is a random value whose top bit marks the final
            // package; the AEAD nonce is that value with the sequence number XOR-ed into its last four bytes (LE).
            header[4..16].copy_from_slice(&self.rand);
            if last {
                header[4] |= FINAL_FLAG;
            } else {
                header[4] &= !FINAL_FLAG;
            }
            nonce.copy_from_slice(&header[4..16]);
            let n = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]) ^ self.seq;
            nonce[8..12].copy_from_slice(&n.to_le_bytes());
        } else {
            // DARE 1.0: sequence number and 8 random bytes in the header, nonce == header[4..16].
            header[4..8].copy_from_slice(&self.seq.to_le_bytes());
            header[8..16].copy_from_slice(&self.rand[..8]);
            nonce.copy_from_slice(&header[4..16]);
        }
        let ct = self.aead.seal(&nonce, &header[0..4], payload);
        self.out.extend_from_slice(&header);
        self.out.extend_from_slice(&ct);
        self.seq = self.seq.wrapping_add(1);
    }

pub(super) fn produce(&mut self) {
        while self.pending.len() > MAX_PAYLOAD_SIZE {
            let chunk: Vec<u8> = self.pending.drain(..MAX_PAYLOAD_SIZE).collect();
            self.seal(&chunk, false);
        }
        if self.input_done && !self.pending.is_empty() {
            let chunk = std::mem::take(&mut self.pending);
            self.seal(&chunk, true);
        }
    }

pub(crate) fn feed(&mut self, data: &[u8]) {
        self.pending.extend_from_slice(data);
        self.produce();
    }

pub(crate) fn finish(&mut self) {
        if !self.input_done {
            self.input_done = true;
            self.produce();
        }
    }

pub(crate) fn available(&self) -> &[u8] {
        &self.out[self.out_pos..]
    }

pub(crate) fn consume(&mut self, n: usize) {
        self.out_pos += n;
        if self.out_pos >= self.out.len() {
            self.out.clear();
            self.out_pos = 0;
        }
    }

pub(crate) fn drained(&self) -> bool {
        self.out_pos >= self.out.len()
    }
}
