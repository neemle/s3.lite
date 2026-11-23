use crate::prelude::Result;

// ---------------------------------------------------------------------------------------------
// Claims

/// Claims must just have a Valid method that determines if the token is invalid for any supported reason.
pub trait Claims: Send + Sync {
    fn valid(&self) -> Result<()>;
    /// JSON encoding of the claims (Go: json.Marshal).
    fn to_json(&self) -> Result<Vec<u8>>;
    /// JSON decoding into the claims (Go: json.Unmarshal).
    fn from_json(&mut self, data: &[u8]) -> Result<()>;
}
