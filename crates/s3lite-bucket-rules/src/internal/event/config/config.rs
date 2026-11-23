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
use crate::internal::event::config::s3_duplicate::check_duplicate_queues;
use crate::internal::event::config::queue::Queue;
use crate::internal::event::config::lambda::Lambda;
use crate::internal::event::config::topic::Topic;

// Config - notification configuration described in
// http://docs.aws.amazon.com/AmazonS3/latest/dev/NotificationHowTo.html
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "NotificationConfiguration")]
pub struct Config {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub xmlns: String,
    // XMLName xml.Name `xml:"NotificationConfiguration"` -- the serde rename above
    #[serde(skip)]
    pub xml_name: String,
    #[serde(rename = "QueueConfiguration", default, skip_serializing_if = "Vec::is_empty")]
    pub queue_list: Vec<Queue>,
    #[serde(rename = "CloudFunctionConfiguration", default, skip_serializing_if = "Vec::is_empty")]
    pub lambda_list: Vec<Lambda>,
    #[serde(rename = "TopicConfiguration", default, skip_serializing_if = "Vec::is_empty")]
    pub topic_list: Vec<Topic>,
}

impl Config {
// UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the element's XML text.
    pub fn unmarshal_xml(&mut self, xml: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type config Config
        let parsed_config: Config = quick_xml::de::from_str(xml)?;

        // Go validates nested elements while decoding (FilterRule, FilterRuleList and Queue UnmarshalXML), in document order.
        for queue in parsed_config.queue_list.iter() {
            queue.validate_elements()?;
        }

        // Empty queue list means user wants to delete the notification configuration.
        check_duplicate_queues(&parsed_config.queue_list)?;

        if parsed_config.lambda_list.len() > 0 || parsed_config.topic_list.len() > 0 {
            return Err(ErrUnsupportedConfiguration {}.into());
        }

        *self = parsed_config;

        Ok(())
    }

// Validate - checks whether config has valid values or not.
    pub fn ensure_valid<L: TargetLookup + ?Sized>(&self, region: &str, target_list: &L) -> Result<()> {
        for queue in self.queue_list.iter() {
            queue.ensure_valid(region, target_list)?;
        }

        Ok(())
    }

// SetRegion - sets region to all queue configuration.
    pub fn set_region(&mut self, region: &str) {
        for i in 0..self.queue_list.len() {
            self.queue_list[i].set_region(region);
        }
    }

// ToRulesMap - converts all queue configuration to RulesMap.
    pub fn to_rules_map(&self) -> RulesMap {
        let mut rules_map: RulesMap = RulesMap::new();

        for queue in self.queue_list.iter() {
            rules_map.add_entry(queue.to_rules_map());
        }

        rules_map
    }
}
