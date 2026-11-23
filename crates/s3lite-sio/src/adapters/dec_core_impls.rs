use std::task::Context as TaskContext;
use std::io::Read;
use std::pin::Pin;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use crate::format::{
    AEAD, Cipher, Config, DecCore, ERR_PACKAGE_OUT_OF_ORDER, ERR_PAYLOAD_TOO_SHORT,
    ERR_UNEXPECTED_DATA, ERR_UNEXPECTED_EOF, ERR_UNSUPPORTED_CIPHER, ERR_UNSUPPORTED_VERSION,
    EncCore, FINAL_FLAG, HEADER_SIZE, MAX_PAYLOAD_SIZE, SioError, TAG_SIZE, VERSION10, VERSION20,
    io_err,
};

impl DecCore {
pub(crate) fn new(cfg: &Config) -> std::result::Result<DecCore, SioError> {
        let settings = cfg.settings()?;
        Ok(DecCore {
            cfg_min: settings.min_version,
            cfg_max: settings.max_version,
            ciphers: settings.ciphers,
            key: settings.key,
            aeads: [None, None],
            seq: cfg.sequence_number,
            version: 0,
            ref_nonce: None,
            saw_package: false,
            finalized: false,
            pending: Vec::new(),
            out: Vec::new(),
            out_pos: 0,
            input_done: false,
            failed: false,
        })
    }

/// The AEAD of the cipher with the header byte `cipher_id`, built on first use.
    pub(crate) fn aead(&mut self, cipher_id: u8) -> std::result::Result<&AEAD, SioError> {
        let cipher = Cipher::from_id(cipher_id)?;
        if !self.ciphers.contains(&cipher) {
            return Err(ERR_UNSUPPORTED_CIPHER);
        }
        let key = self.key;
        Ok(self.aeads[cipher.index()].get_or_insert_with(|| AEAD::new(cipher, &key)))
    }

/// Decrypts as many complete packages from `pending` as possible.
    pub(super) fn produce(&mut self) -> std::result::Result<(), SioError> {
        loop {
            match self.decrypt_next_package() {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(error) => {
                    self.failed = true;
                    return Err(error);
                }
            }
        }
    }

/// Decrypts the first package of `pending` into `out`; `false` when it is not complete yet (or nothing is pending).
    fn decrypt_next_package(&mut self) -> std::result::Result<bool, SioError> {
        let Some((version, payload, total)) = self.pending_package()? else {
            return Ok(false);
        };
        let mut header = [0u8; HEADER_SIZE];
        header.copy_from_slice(&self.pending[..HEADER_SIZE]);
        let (nonce, is_final) = self.package_nonce(version, &header, payload)?;
        let ct: Vec<u8> = self.pending[HEADER_SIZE..total].to_vec();
        let plain = self.aead(header[1])?.open(&nonce, &header[0..4], &ct)?;
        self.out.extend_from_slice(&plain);
        self.pending.drain(..total);
        self.seq = self.seq.wrapping_add(1);
        self.saw_package = true;
        self.version = version;
        if is_final {
            self.finalized = true;
        }
        Ok(true)
    }

/// The version, payload size and total size of the first package of `pending`; `None` when it is not complete yet
    /// (or nothing is pending).
    fn pending_package(&self) -> std::result::Result<Option<(u8, usize, usize)>, SioError> {
        if self.pending.is_empty() {
            return Ok(None);
        }
        if self.finalized {
            return Err(ERR_UNEXPECTED_DATA);
        }
        if self.pending.len() < HEADER_SIZE {
            return Ok(None);
        }
        let version = self.pending[0];
        if (version != VERSION10 && version != VERSION20) || version < self.cfg_min || version > self.cfg_max {
            return Err(ERR_UNSUPPORTED_VERSION);
        }
        let payload = u16::from_le_bytes([self.pending[2], self.pending[3]]) as usize + 1;
        let total = HEADER_SIZE + payload + TAG_SIZE;
        Ok((self.pending.len() >= total).then_some((version, payload, total)))
    }

/// The AEAD nonce of the package with `header` and whether it is the final one; checks the package's place in the stream.
    fn package_nonce(&mut self, version: u8, header: &[u8; HEADER_SIZE], payload: usize) -> std::result::Result<([u8; 12], bool), SioError> {
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&header[4..16]);
        if version != VERSION20 {
            let seq = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            if seq != self.seq {
                return Err(ERR_PACKAGE_OUT_OF_ORDER);
            }
            return Ok((nonce, false));
        }
        // DARE 2.0: random 12 byte value (top bit of byte 4 = final flag) with the sequence number XOR-ed
        // into its last four bytes; all packages of a stream carry the same value apart from the flag.
        let is_final = header[4] & FINAL_FLAG != 0;
        let mut ref_nonce = match self.ref_nonce {
            Some(value) => value,
            None => {
                self.ref_nonce = Some(nonce);
                nonce
            }
        };
        if is_final {
            ref_nonce[0] |= FINAL_FLAG;
        }
        if ref_nonce != nonce {
            return Err(ERR_PACKAGE_OUT_OF_ORDER);
        }
        if !is_final && payload != MAX_PAYLOAD_SIZE {
            return Err(ERR_PAYLOAD_TOO_SHORT);
        }
        let n = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]) ^ self.seq;
        nonce[8..12].copy_from_slice(&n.to_le_bytes());
        Ok((nonce, is_final))
    }

pub(super) fn feed(&mut self, data: &[u8]) -> std::result::Result<(), SioError> {
        self.pending.extend_from_slice(data);
        self.produce()
    }

pub(super) fn finish(&mut self) -> std::result::Result<(), SioError> {
        self.input_done = true;
        self.produce()?;
        if !self.pending.is_empty() {
            self.failed = true;
            return Err(ERR_UNEXPECTED_EOF);
        }
        if self.saw_package && self.version == VERSION20 && !self.finalized {
            // truncated stream: the final package is missing.
            self.failed = true;
            return Err(ERR_UNEXPECTED_EOF);
        }
        Ok(())
    }

pub(super) fn available(&self) -> &[u8] {
        &self.out[self.out_pos..]
    }

pub(super) fn consume(&mut self, n: usize) {
        self.out_pos += n;
        if self.out_pos >= self.out.len() {
            self.out.clear();
            self.out_pos = 0;
        }
    }

pub(super) fn drained(&self) -> bool {
        self.out_pos >= self.out.len()
    }
}
