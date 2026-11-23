// Integrity failures of an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum TamperError {
    /// the object was modified (Go `cmd/encryption-v1.go`; `cmd::encryption_v1` re-exports it, the
    /// ErrObjectTampered description below is its text).
    #[error("The requested object was modified and may be compromised")]
    ObjectTampered,
}
