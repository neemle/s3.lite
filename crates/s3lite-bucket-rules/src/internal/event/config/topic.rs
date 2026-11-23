use serde::{Deserialize, Serialize};

// Unused. Available for completion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "topic")]
pub struct Topic {
    #[serde(rename = "Topic")]
    pub arn: String,
}
