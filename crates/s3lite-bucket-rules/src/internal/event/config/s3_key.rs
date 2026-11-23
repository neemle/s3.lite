use std::collections::HashSet as StringSet;
use crate::internal::event::arn::ARN;
use crate::internal::event::errors::{
    ErrARNNotFound, ErrDuplicateEventName, ErrDuplicateQueueConfiguration, ErrFilterNamePrefix,
    ErrFilterNameSuffix, ErrInvalidFilterName, ErrUnknownRegion, ErrUnsupportedConfiguration,
};
use crate::internal::event::name::Name;
use crate::internal::event::rules::new_pattern;
use crate::internal::event::rulesmap::{RulesMap, new_rules_map};
use crate::internal::event::targetlookup::TargetLookup;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::event::config::filter_rule_list::FilterRuleList;

// S3Key - represents elements inside <S3Key>...</S3Key>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Key {
    #[serde(rename = "S3Key", default)]
    pub(crate) rule_list: FilterRuleList,
}
