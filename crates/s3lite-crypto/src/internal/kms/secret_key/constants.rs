
// The IV and nonce a data key ciphertext ends with: 16 + 12 random bytes.
pub(super) const RAND_SIZE: usize = 28;

pub(super) const IV_SIZE: usize = 16;

pub(super) const NONCE_SIZE: usize = 12;

pub(super) const AES256GCM: &str = "AES-256-GCM-HMAC-SHA-256";

pub(super) const CHACHA20POLY1305: &str = "ChaCha20Poly1305";
