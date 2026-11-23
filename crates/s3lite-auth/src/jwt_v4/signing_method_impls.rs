use crate::prelude::Result;
use std::sync::Arc;
use std::any::Any;

// ---------------------------------------------------------------------------------------------
// SigningMethod

/// SigningMethod can be used add new methods for signing or verifying tokens.
pub trait SigningMethod: Send + Sync {
    /// Verify returns nil if signature is valid. `signature` is the base64url encoded third segment.
    fn verify(&self, signing_string: &str, signature: &str, key: &dyn Any) -> Result<()>;
    /// Sign returns the base64url encoded signature.
    fn sign(&self, signing_string: &str, key: &dyn Any) -> Result<String>;
    /// Alg returns the alg identifier for this method (example: 'HS256').
    fn alg(&self) -> String;
    /// Clones the method into an Arc (Go: interface values are shared).
    fn clone_arc(&self) -> Arc<dyn SigningMethod>;
}
