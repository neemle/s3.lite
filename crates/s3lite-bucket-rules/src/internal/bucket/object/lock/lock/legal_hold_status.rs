use serde::{Deserialize, Serialize};

/// LegalHoldStatus - object legal hold status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LegalHoldStatus(pub String);

impl LegalHoldStatus {
/// Valid - returns true if legal hold status has valid values
    pub fn valid(&self) -> bool {
        matches!(self.0.as_str(), "ON" | "OFF")
    }
}

impl std::fmt::Display for LegalHoldStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
