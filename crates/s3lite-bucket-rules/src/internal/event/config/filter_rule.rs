use serde::{Deserialize, Serialize};

// stands in for S3 client set.StringSet

// FilterRule - represents elements inside <FilterRule>...</FilterRule>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FilterRule {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Value")]
    pub value: String,
}
