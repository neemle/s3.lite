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
use crate::internal::event::config::s3_key::S3Key;

// quick-xml cannot deserialize through `#[serde(flatten)]` (lists and nested elements fail), so the embedded
// `common` struct of Go is read through this flat mirror.
#[derive(Deserialize)]
#[serde(rename = "queueXML")]
pub(super) struct QueueXML {
    #[serde(rename = "Id", default)]
    pub(super) id: String,
    #[serde(rename = "Filter", default)]
    pub(super) filter: S3Key,
    #[serde(rename = "Event", default)]
    pub(super) events: Vec<Name>,
    #[serde(rename = "Queue", default)]
    pub(super) arn: ARN,
}
