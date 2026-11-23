
// MACRequest is a structure containing fields
// and options for generating message authentication
// codes (MAC).
#[derive(Debug, Clone, Default)]
pub struct MACRequest {
    // Name is the name of the master key used decrypt
    // the ciphertext.
    pub name: String,

    pub version: i64,

    pub message: Vec<u8>,
}
