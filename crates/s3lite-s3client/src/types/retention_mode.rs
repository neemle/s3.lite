use serde::{Deserialize, Serialize};

/// RetentionMode - object retention mode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RetentionMode(pub String);
