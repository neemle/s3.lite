use serde::{Deserialize, Serialize};
use crate::internal::bucket::object::lock::lock::DefaultRetention;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConfigRule {
    #[serde(rename = "DefaultRetention")]
    pub default_retention: DefaultRetention,
}
