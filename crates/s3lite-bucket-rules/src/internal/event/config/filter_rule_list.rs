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
use crate::internal::event::config::filter_rule::FilterRule;

// FilterRuleList - represents multiple <FilterRule>...</FilterRule>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FilterRuleList {
    #[serde(rename = "FilterRule", default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<FilterRule>,
}

impl FilterRuleList {
// FilterRuleList must have only one prefix and/or suffix.
    pub(super) fn check_unique_names(&self) -> Result<()> {
        let mut name_set: StringSet<String> = StringSet::new();
        for rule in self.rules.iter() {
            if name_set.insert(rule.name.clone()) {
                continue;
            }
            return Err(match rule.name.as_str() {
                "prefix" => ErrFilterNamePrefix {}.into(),
                _ => ErrFilterNameSuffix {}.into(),
            });
        }
        Ok(())
    }

pub fn is_empty(&self) -> bool {
        self.rules.len() == 0
    }

// Pattern - returns pattern using prefix and suffix values.
    pub(crate) fn pattern(&self) -> String {
        let mut prefix = String::new();
        let mut suffix = String::new();

        // Every name was checked to be `prefix` or `suffix` when the configuration was read.
        for rule in self.rules.iter() {
            if rule.name == "prefix" {
                prefix = rule.value.clone();
            } else {
                suffix = rule.value.clone();
            }
        }

        new_pattern(&prefix, &suffix)
    }
}
