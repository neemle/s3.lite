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

// Unused.  Available for completion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "lambda")]
pub struct Lambda {
    #[serde(rename = "CloudFunction")]
    pub arn: String,
}
