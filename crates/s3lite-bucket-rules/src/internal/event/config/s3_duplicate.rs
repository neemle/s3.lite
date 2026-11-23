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
use crate::internal::event::config::queue::Queue;
use crate::internal::event::config::config::Config;

// S3Key.MarshalXML writes nothing for an empty rule list, so the <Filter> element is omitted.
fn s3_key_is_empty(k: &S3Key) -> bool {
    k.rule_list.is_empty()
}

// Whether `later` repeats `first`; the region is ignored when `first` has none (server region not set).
fn is_duplicate_queue(first: &Queue, later: &Queue) -> bool {
    let mut later = later.clone();
    // Removes the region from ARN if server region is not set
    if later.arn.region != "" && first.arn.region == "" {
        later.arn.region = String::new();
    }
    *first == later
}

pub(super) fn check_duplicate_queues(queues: &[Queue]) -> Result<()> {
    for (i, q1) in queues.iter().enumerate() {
        if queues[i + 1..].iter().any(|q2| is_duplicate_queue(q1, q2)) {
            return Err(ErrDuplicateQueueConfiguration { queue: q1.clone() }.into());
        }
    }
    Ok(())
}

// ParseConfig - parses data in reader to notification configuration.
pub fn parse_config<R: std::io::Read, L: TargetLookup + ?Sized>(mut reader: R, region: &str, target_list: &L) -> Result<Config> {
    let mut config: Config = Config::default();

    let mut buffer = String::new();
    reader.read_to_string(&mut buffer)?;
    config.unmarshal_xml(&buffer)?;

    config.ensure_valid(region, target_list)?;

    config.set_region(region);
    // If xml namespace is empty, set a default value before returning.
    if config.xmlns == "" {
        config.xmlns = "http://s3.amazonaws.com/doc/2006-03-01/".to_string();
    }
    Ok(config)
}
