use crate::prelude::*;
use aes_gcm::aead::array::Array;
use aes_gcm::aead::{Aead, KeyInit, Payload};

// ---------------------------------------------------------------------------------------------
// Constants

/// Version20 specifies version 2.0
pub const VERSION20: u8 = 0x20;
/// Version10 specifies version 1.0
pub const VERSION10: u8 = 0x10;

/// CipherSuite is a DARE cipher suite id (byte).
pub type CipherSuite = u8;

/// AES_GCM specifies the cipher suite AES-GCM with 256 bit keys (Go: sio.AES_256_GCM, a byte).
pub const AES_GCM: u8 = 0x00;
/// CHACHA20_POLY1305 specifies the cipher suite ChaCha20Poly1305 with 256 bit keys.
pub const CHACHA20_POLY1305: u8 = 0x01;

pub(super) const HEADER_SIZE: usize = 16;
pub(super) const MAX_PAYLOAD_SIZE: usize = 1 << 16;
pub(super) const TAG_SIZE: usize = 16;
pub(super) const MAX_PACKAGE_SIZE: usize = MAX_PAYLOAD_SIZE + HEADER_SIZE + TAG_SIZE;
pub(super) const MAX_DECRYPTED_SIZE: u64 = 1 << 48;
pub(super) const MAX_ENCRYPTED_SIZE: u64 = MAX_DECRYPTED_SIZE + ((HEADER_SIZE + TAG_SIZE) as u64) * (MAX_DECRYPTED_SIZE / (MAX_PAYLOAD_SIZE as u64));
pub(super) const FINAL_FLAG: u8 = 0x80;

// ---------------------------------------------------------------------------------------------
// Errors

/// Error is the error type of this package. Compare with the statics below via `==` / `to_string()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SioError(pub &'static str);

impl std::fmt::Display for SioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for SioError {}

/// NotAuthentic is returned when the ciphertext is not authentic (also the sio-go name).
pub const NOT_AUTHENTIC: SioError = SioError("sio: data is not authentic");
pub const ERR_NOT_AUTHENTIC: SioError = SioError("sio: data is not authentic");
pub const ERR_UNEXPECTED_EOF: SioError = SioError("sio: unexpected EOF");
pub const ERR_UNEXPECTED_DATA: SioError = SioError("sio: unexpected data after final package");
pub const ERR_INVALID_KEY_SIZE: SioError = SioError("sio: invalid key size");
pub const ERR_UNSUPPORTED_VERSION: SioError = SioError("sio: unsupported version");
pub const ERR_UNSUPPORTED_CIPHER: SioError = SioError("sio: unsupported cipher suite");
pub const ERR_PACKAGE_OUT_OF_ORDER: SioError = SioError("sio: sequence number mismatch");
pub const ERR_PAYLOAD_TOO_SHORT: SioError = SioError("sio: payload too short");
pub const ERR_PLAINTEXT_TOO_LARGE: SioError = SioError("sio: plaintext is too large");
pub const ERR_CIPHERTEXT_TOO_LARGE: SioError = SioError("sio: ciphertext is too large");

pub(super) fn io_err(error: SioError) -> std::io::Error {
    let kind = if error == ERR_UNEXPECTED_EOF { std::io::ErrorKind::UnexpectedEof } else { std::io::ErrorKind::InvalidData };
    std::io::Error::new(kind, error)
}

// ---------------------------------------------------------------------------------------------
// Config

/// A Config describes a DARE encryption/decryption configuration.
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// The minimal supported version of the format. If 0, Version10 is used.
    pub min_version: u8,
    /// The highest supported version of the format. If 0, Version20 is used.
    pub max_version: u8,
    /// A list of supported cipher suites. If empty, all (AES_GCM, CHACHA20_POLY1305) are supported;
    /// encryption uses the first entry (or the hardware preferred one).
    pub cipher_suites: Vec<u8>,
    /// The secret encryption key. It must be 32 bytes long.
    pub key: Vec<u8>,
    /// The first expected sequence number (decryption) / first sequence number (encryption).
    pub sequence_number: u32,
    /// Optional 12 byte nonce; bytes 4..12 become the per-stream random part of every package.
    /// If None, 8 random bytes are generated.
    pub nonce: Option<[u8; 12]>,
}

impl Config {
    pub(super) fn min_version(&self) -> u8 {
        if self.min_version == 0 { VERSION10 } else { self.min_version }
    }

    pub(super) fn max_version(&self) -> u8 {
        if self.max_version == 0 { VERSION20 } else { self.max_version }
    }

    pub(super) fn cipher_suites(&self) -> Vec<u8> {
        if self.cipher_suites.is_empty() {
            default_cipher_suites(sioutil::native_aes())
        } else {
            self.cipher_suites.clone()
        }
    }

    pub(super) fn validate(&self) -> std::result::Result<(), SioError> {
        if self.key.len() != 32 {
            return Err(ERR_INVALID_KEY_SIZE);
        }
        let (min, max) = (self.min_version(), self.max_version());
        if (min != VERSION10 && min != VERSION20) || (max != VERSION10 && max != VERSION20) || min > max {
            return Err(ERR_UNSUPPORTED_VERSION);
        }
        for suite in self.cipher_suites.iter() {
            if *suite != AES_GCM && *suite != CHACHA20_POLY1305 {
                return Err(ERR_UNSUPPORTED_CIPHER);
            }
        }
        Ok(())
    }
}

/// The cipher suites used when `Config::CipherSuites` is empty: the hardware accelerated one first.
pub(super) fn default_cipher_suites(native_aes: bool) -> Vec<u8> {
    if native_aes {
        vec![AES_GCM, CHACHA20_POLY1305]
    } else {
        vec![CHACHA20_POLY1305, AES_GCM]
    }
}

pub mod sioutil {
    /// NativeAES returns true if the CPU has hardware AES support.
    pub fn native_aes() -> bool {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            std::is_x86_feature_detected!("aes")
        }
        #[cfg(target_arch = "aarch64")]
        {
            std::arch::is_aarch64_feature_detected!("aes")
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
        {
            false
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Sizes

/// EncryptedSize computes the size of an encrypted data stream from the plaintext size.
pub fn encrypted_size(size: u64) -> Result<u64> {
    if size > MAX_DECRYPTED_SIZE {
        return Err(anyhow::Error::new(ERR_PLAINTEXT_TOO_LARGE));
    }
    let mut enc_size = (size / MAX_PAYLOAD_SIZE as u64) * MAX_PACKAGE_SIZE as u64;
    let remainder = size % MAX_PAYLOAD_SIZE as u64;
    if remainder > 0 {
        enc_size += remainder + (HEADER_SIZE + TAG_SIZE) as u64;
    }
    Ok(enc_size)
}

/// DecryptedSize computes the size of a decrypted data stream from the ciphertext size.
pub fn decrypted_size(size: u64) -> Result<u64> {
    if size > MAX_ENCRYPTED_SIZE {
        return Err(anyhow::Error::new(ERR_CIPHERTEXT_TOO_LARGE));
    }
    let mut dec_size = (size / MAX_PACKAGE_SIZE as u64) * MAX_PAYLOAD_SIZE as u64;
    let remainder = size % MAX_PACKAGE_SIZE as u64;
    if remainder > 0 {
        if remainder <= (HEADER_SIZE + TAG_SIZE) as u64 {
            return Err(anyhow::Error::new(ERR_PAYLOAD_TOO_SHORT));
        }
        dec_size += remainder - (HEADER_SIZE + TAG_SIZE) as u64;
    }
    Ok(dec_size)
}

// ---------------------------------------------------------------------------------------------
// AEAD wrapper

pub(super) enum AEAD {
    Aes(aes_gcm::Aes256Gcm),
    ChaCha(chacha20poly1305::ChaCha20Poly1305),
}

impl AEAD {
    pub(super) fn new(cipher: u8, key: &[u8]) -> std::result::Result<AEAD, SioError> {
        match cipher {
            AES_GCM => aes_gcm::Aes256Gcm::new_from_slice(key).map(AEAD::Aes).map_err(|_| ERR_INVALID_KEY_SIZE),
            CHACHA20_POLY1305 => chacha20poly1305::ChaCha20Poly1305::new_from_slice(key).map(AEAD::ChaCha).map_err(|_| ERR_INVALID_KEY_SIZE),
            _ => Err(ERR_UNSUPPORTED_CIPHER),
        }
    }

    pub(super) fn seal(&self, nonce: &[u8], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let n = Array::try_from(nonce).expect("AEAD nonce length");
        let payload = Payload { msg: plaintext, aad };
        match self {
            AEAD::Aes(cipher) => cipher.encrypt(&n, payload).expect("aead seal"),
            AEAD::ChaCha(cipher) => cipher.encrypt(&n, payload).expect("aead seal"),
        }
    }

    pub(super) fn open(&self, nonce: &[u8], aad: &[u8], ciphertext: &[u8]) -> std::result::Result<Vec<u8>, SioError> {
        let n = Array::try_from(nonce).expect("AEAD nonce length");
        let payload = Payload { msg: ciphertext, aad };
        match self {
            AEAD::Aes(cipher) => cipher.decrypt(&n, payload).map_err(|_| NOT_AUTHENTIC),
            AEAD::ChaCha(cipher) => cipher.decrypt(&n, payload).map_err(|_| NOT_AUTHENTIC),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Transform cores (IO-agnostic state machines)

pub(super) struct EncCore {
    pub(super) aead: AEAD,
    pub(super) cipher_id: u8,
    pub(super) version: u8,
    pub(super) seq: u32,
    pub(super) rand: [u8; 12], // V10 uses the first 8 bytes, V20 all 12 (the top bit of byte 0 is the final flag)
    pub(super) pending: Vec<u8>,
    pub(super) out: Vec<u8>,
    pub(super) out_pos: usize,
    pub(super) input_done: bool,
}

impl EncCore {
    pub(super) fn new(cfg: &Config) -> std::result::Result<EncCore, SioError> {
        cfg.validate()?;
        let version = cfg.max_version();
        let cipher_id = cfg.cipher_suites()[0];
        let aead = AEAD::new(cipher_id, &cfg.key)?;
        let mut rand = [0u8; 12];
        match cfg.nonce {
            Some(n) => rand = n,
            None => {
                use rand::Rng;
                rand::rng().fill_bytes(&mut rand);
            }
        }
        Ok(EncCore { aead, cipher_id, version, seq: cfg.sequence_number, rand, pending: Vec::new(), out: Vec::new(), out_pos: 0, input_done: false })
    }

    pub(super) fn seal(&mut self, payload: &[u8], last: bool) {
        let mut header = [0u8; HEADER_SIZE];
        header[0] = self.version;
        header[1] = self.cipher_id;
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

    pub(super) fn feed(&mut self, data: &[u8]) {
        self.pending.extend_from_slice(data);
        self.produce();
    }

    pub(super) fn finish(&mut self) {
        if !self.input_done {
            self.input_done = true;
            self.produce();
        }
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

pub(super) struct DecCore {
    pub(super) cfg_min: u8,
    pub(super) cfg_max: u8,
    pub(super) ciphers: Vec<u8>,
    pub(super) key: Vec<u8>,
    pub(super) aeads: [Option<AEAD>; 2],
    pub(super) seq: u32,
    pub(super) version: u8,
    pub(super) ref_nonce: Option<[u8; 12]>,
    pub(super) saw_package: bool,
    pub(super) finalized: bool,
    pub(super) pending: Vec<u8>,
    pub(super) out: Vec<u8>,
    pub(super) out_pos: usize,
    pub(super) input_done: bool,
    pub(super) failed: bool,
}
