
// SealedParts are the pieces of a stored data key needed to open it.
pub(super) struct SealedParts<'a> {
    pub(super) iv: [u8; 16],
    pub(super) nonce: [u8; 12],
    pub(super) ciphertext: &'a [u8],
    pub(super) aad: &'a [u8],
}
