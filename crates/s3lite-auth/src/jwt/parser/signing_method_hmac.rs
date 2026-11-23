use crate::jwt::parser::CryptoHash;

// SigningMethodHMAC - Implements the HMAC-SHA family of signing methods signing methods
// Expects key type of []byte for both signing and validation
pub struct SigningMethodHMAC {
    pub name: String,
    pub(crate) hash: CryptoHash,
}
