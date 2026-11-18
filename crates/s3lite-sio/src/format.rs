use crate::prelude::*;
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

/// A DARE cipher suite; the id is the byte of the package header.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cipher {
    AesGcm,
    ChaCha20Poly1305,
}

impl Cipher {
    pub(super) fn from_id(id: u8) -> std::result::Result<Cipher, SioError> {
        match id {
            AES_GCM => Ok(Cipher::AesGcm),
            CHACHA20_POLY1305 => Ok(Cipher::ChaCha20Poly1305),
            _ => Err(ERR_UNSUPPORTED_CIPHER),
        }
    }

    pub(super) fn id(self) -> u8 {
        match self {
            Cipher::AesGcm => AES_GCM,
            Cipher::ChaCha20Poly1305 => CHACHA20_POLY1305,
        }
    }

    /// The slot of the cipher in a table of two.
    pub(super) fn index(self) -> usize {
        usize::from(self.id())
    }
}

/// The checked and defaulted parts of a [`Config`]: what the transform cores are built from.
pub(super) struct Settings {
    pub(super) key: [u8; 32],
    pub(super) min_version: u8,
    pub(super) max_version: u8,
    /// The accepted ciphers; encryption uses the first one. Never empty.
    pub(super) ciphers: Vec<Cipher>,
}

impl Config {
    pub(super) fn settings(&self) -> std::result::Result<Settings, SioError> {
        let key = <[u8; 32]>::try_from(self.key.as_slice()).map_err(|_| ERR_INVALID_KEY_SIZE)?;
        let min_version = if self.min_version == 0 { VERSION10 } else { self.min_version };
        let max_version = if self.max_version == 0 { VERSION20 } else { self.max_version };
        let is_version = |version: u8| version == VERSION10 || version == VERSION20;
        if !(is_version(min_version) && is_version(max_version) && min_version <= max_version) {
            return Err(ERR_UNSUPPORTED_VERSION);
        }
        let ciphers = if self.cipher_suites.is_empty() {
            default_ciphers(sioutil::native_aes())
        } else {
            self.cipher_suites.iter().map(|id| Cipher::from_id(*id)).collect::<std::result::Result<Vec<Cipher>, SioError>>()?
        };
        Ok(Settings { key, min_version, max_version, ciphers })
    }
}

/// The ciphers used when `Config::cipher_suites` is empty: the hardware accelerated one first.
pub(super) fn default_ciphers(native_aes: bool) -> Vec<Cipher> {
    if native_aes {
        vec![Cipher::AesGcm, Cipher::ChaCha20Poly1305]
    } else {
        vec![Cipher::ChaCha20Poly1305, Cipher::AesGcm]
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
    pub(super) fn new(cipher: Cipher, key: &[u8; 32]) -> AEAD {
        match cipher {
            Cipher::AesGcm => AEAD::Aes(aes_gcm::Aes256Gcm::new(key.into())),
            Cipher::ChaCha20Poly1305 => AEAD::ChaCha(chacha20poly1305::ChaCha20Poly1305::new(key.into())),
        }
    }

    pub(super) fn seal(&self, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let payload = Payload { msg: plaintext, aad };
        match self {
            AEAD::Aes(cipher) => cipher.encrypt(nonce.into(), payload).expect("aead seal"),
            AEAD::ChaCha(cipher) => cipher.encrypt(nonce.into(), payload).expect("aead seal"),
        }
    }

    pub(super) fn open(&self, nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> std::result::Result<Vec<u8>, SioError> {
        let payload = Payload { msg: ciphertext, aad };
        match self {
            AEAD::Aes(cipher) => cipher.decrypt(nonce.into(), payload).map_err(|_| NOT_AUTHENTIC),
            AEAD::ChaCha(cipher) => cipher.decrypt(nonce.into(), payload).map_err(|_| NOT_AUTHENTIC),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Transform cores (IO-agnostic state machines)

pub(super) struct EncCore {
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
    pub(super) fn new(cfg: &Config) -> std::result::Result<EncCore, SioError> {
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
    pub(super) ciphers: Vec<Cipher>,
    pub(super) key: [u8; 32],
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
