
// OperationTimedOut - a timeout occurred.
#[derive(Debug, Clone, Default)]
pub struct OperationTimedOut {}

impl OperationTimedOut {
pub fn error(&self) -> String {
        "Operation timed out".to_string()
    }
}

impl std::fmt::Display for OperationTimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for OperationTimedOut {}
