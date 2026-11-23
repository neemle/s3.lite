
// The cipher a stored data key ciphertext was sealed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SecretKeyType {
    #[default]
    Aes256,
    ChaCha20,
}
