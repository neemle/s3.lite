use serde::{Deserialize, Serialize};
use crate::internal::event::config::FilterRuleList;

// S3Key - represents elements inside <S3Key>...</S3Key>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Key {
    #[serde(rename = "S3Key", default)]
    pub(crate) rule_list: FilterRuleList,
}
