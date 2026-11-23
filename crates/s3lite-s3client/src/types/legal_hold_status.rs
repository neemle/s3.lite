use serde::{Deserialize, Serialize};

/// LegalHoldStatus - object legal hold status.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LegalHoldStatus(pub String);
