use serde::{Deserialize, Serialize};

// Unused.  Available for completion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "lambda")]
pub struct Lambda {
    #[serde(rename = "CloudFunction")]
    pub arn: String,
}
