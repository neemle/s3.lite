use serde::{Deserialize, Serialize};

/// RetMode - object retention mode.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RetMode(pub String);

impl RetMode {
/// Valid - returns if retention mode is valid
    pub fn valid(&self) -> bool {
        matches!(self.0.as_str(), "GOVERNANCE" | "COMPLIANCE")
    }
}

impl std::fmt::Display for RetMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
