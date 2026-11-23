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
use crate::internal::event::config::common::Common;
use crate::internal::event::config::queue_xml::QueueXML;

// Queue - represents elements inside <QueueConfiguration>
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Queue {
    #[serde(flatten)]
    pub common: Common,
    #[serde(rename = "Queue", default)]
    pub arn: ARN,
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let queue = QueueXML::deserialize(deserializer)?;
        Ok(Queue { common: Common { id: queue.id, filter: queue.filter, events: queue.events }, arn: queue.arn })
    }
}

impl Queue {
// The queue must name at least one event, each at most once.
    fn check_events(&self) -> Result<()> {
        if self.common.events.is_empty() {
            return Err(anyhow!("missing event name(s)"));
        }

        let mut event_string_set: StringSet<String> = StringSet::new();
        for event_name in self.common.events.iter() {
            if !event_string_set.insert(event_name.string()) {
                return Err(ErrDuplicateEventName { event_name: event_name.clone() }.into());
            }
        }
        Ok(())
    }

// The checks Go runs on the nested elements while decoding a queue, in document order.
    pub(super) fn validate_elements(&self) -> Result<()> {
        let filter_rules = &self.common.filter.rule_list;
        for rule in filter_rules.rules.iter() {
            if rule.name != "prefix" && rule.name != "suffix" {
                return Err(ErrInvalidFilterName { filter_name: rule.name.clone() }.into());
            }
        }
        filter_rules.check_unique_names()?;
        self.check_events()
    }

// Validate - checks whether queue has valid values or not.
    pub fn ensure_valid<L: TargetLookup + ?Sized>(&self, region: &str, target_list: &L) -> Result<()> {
        if self.arn.region == "" {
            if !target_list.exists(&self.arn.target_id) {
                return Err(ErrARNNotFound { arn: self.arn.clone() }.into());
            }
            return Ok(());
        }

        if region != "" && self.arn.region != region {
            return Err(ErrUnknownRegion { region: self.arn.region.clone() }.into());
        }

        if !target_list.exists(&self.arn.target_id) {
            return Err(ErrARNNotFound { arn: self.arn.clone() }.into());
        }

        Ok(())
    }

// SetRegion - sets region value to queue's ARN.
    pub fn set_region(&mut self, region: &str) {
        self.arn.region = region.to_string();
    }

// ToRulesMap - converts Queue to RulesMap
    pub fn to_rules_map(&self) -> RulesMap {
        let pattern = self.common.filter.rule_list.pattern();
        new_rules_map(&self.common.events, &pattern, self.arn.target_id.clone())
    }
}
