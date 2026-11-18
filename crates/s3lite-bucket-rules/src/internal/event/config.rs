//! PORT OF go-src/internal/event/config.go (326 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::collections::HashSet as StringSet; // stands in for S3 client set.StringSet

// ValidateFilterRuleValue - checks if given value is filter rule value or not.
pub fn validate_filter_rule_value(value: &str) -> Result<()> {
    for segment in value.split('/') {
        if segment == "." || segment == ".." {
            return Err(ErrInvalidFilterValue { filter_value: value.to_string() }.into());
        }
    }

    // utf8.ValidString is always true for a Rust &str
    if value.len() <= 1024 && !value.contains('\\') {
        return Ok(());
    }

    Err(ErrInvalidFilterValue { filter_value: value.to_string() }.into())
}

// FilterRule - represents elements inside <FilterRule>...</FilterRule>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterRule {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Value")]
    pub value: String,
}

impl FilterRule {
    pub fn is_empty(&self) -> bool {
        self.name == "" && self.value == ""
    }

    // MarshalXML implements a custom marshaller to support `omitempty` feature.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element as a string (None when empty).
    pub fn marshal_xml(&self, start: &str) -> Result<Option<String>> {
        if self.is_empty() {
            return Ok(None);
        }
        // type filterRuleWrapper FilterRule
        Ok(Some(quick_xml::se::to_string_with_root(start, self)?))
    }

    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the element's XML text.
    pub fn unmarshal_xml(&mut self, xml: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type filterRule FilterRule
        let rule: FilterRule = quick_xml::de::from_str(xml)?;

        if rule.name != "prefix" && rule.name != "suffix" {
            return Err(ErrInvalidFilterName { filter_name: rule.name }.into());
        }

        validate_filter_rule_value(&self.value)?;

        *self = rule;

        Ok(())
    }
}

// FilterRuleList - represents multiple <FilterRule>...</FilterRule>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FilterRuleList {
    #[serde(rename = "FilterRule", default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<FilterRule>,
}

impl FilterRuleList {

    // FilterRuleList must have only one prefix and/or suffix.
    fn check_unique_names(&self) -> Result<()> {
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
    pub fn pattern(&self) -> String {
        let mut prefix = String::new();
        let mut suffix = String::new();

        for rule in self.rules.iter() {
            match rule.name.as_str() {
                "prefix" => {
                    prefix = rule.value.clone();
                }
                "suffix" => {
                    suffix = rule.value.clone();
                }
                _ => {}
            }
        }

        new_pattern(&prefix, &suffix)
    }
}

// S3Key - represents elements inside <S3Key>...</S3Key>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Key {
    #[serde(rename = "S3Key", default)]
    pub(crate) rule_list: FilterRuleList,
}

impl S3Key {
    // MarshalXML implements a custom marshaller to support `omitempty` feature.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element as a string (None when empty).
    pub fn marshal_xml(&self, start: &str) -> Result<Option<String>> {
        if self.rule_list.is_empty() {
            return Ok(None);
        }
        // type s3KeyWrapper S3Key
        Ok(Some(quick_xml::se::to_string_with_root(start, self)?))
    }
}

// common - represents common elements inside <QueueConfiguration>, <CloudFunctionConfiguration>
// and <TopicConfiguration>
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "common")]
pub struct Common {
    #[serde(rename = "Id", default)]
    pub id: String,
    #[serde(rename = "Filter", default, skip_serializing_if = "s3_key_is_empty")]
    pub filter: S3Key,
    #[serde(rename = "Event", default)]
    pub events: Vec<Name>,
}

// S3Key.MarshalXML writes nothing for an empty rule list, so the <Filter> element is omitted.
fn s3_key_is_empty(k: &S3Key) -> bool {
    k.rule_list.is_empty()
}

// Queue - represents elements inside <QueueConfiguration>
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Queue {
    #[serde(flatten)]
    pub common: Common,
    #[serde(rename = "Queue", default)]
    pub arn: ARN,
}

// quick-xml cannot deserialize through `#[serde(flatten)]` (lists and nested elements fail), so the embedded
// `common` struct of Go is read through this flat mirror.
#[derive(Deserialize)]
#[serde(rename = "queueXML")]
struct QueueXML {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "Filter", default)]
    filter: S3Key,
    #[serde(rename = "Event", default)]
    events: Vec<Name>,
    #[serde(rename = "Queue", default)]
    arn: ARN,
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let queue = QueueXML::deserialize(deserializer)?;
        Ok(Queue { common: Common { id: queue.id, filter: queue.filter, events: queue.events }, arn: queue.arn })
    }
}

impl Queue {
    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the element's XML text.
    pub fn unmarshal_xml(&mut self, xml: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type queue Queue
        let parsed_queue: Queue = quick_xml::de::from_str(xml)?;

        parsed_queue.check_events()?;

        *self = parsed_queue;

        Ok(())
    }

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
    fn validate_elements(&self) -> Result<()> {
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

// Unused.  Available for completion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "lambda")]
pub struct Lambda {
    #[serde(rename = "CloudFunction")]
    pub arn: String,
}

// Unused. Available for completion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "topic")]
pub struct Topic {
    #[serde(rename = "Topic")]
    pub arn: String,
}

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

// Whether `later` repeats `first`; the region is ignored when `first` has none (server region not set).
fn is_duplicate_queue(first: &Queue, later: &Queue) -> bool {
    let mut later = later.clone();
    // Removes the region from ARN if server region is not set
    if later.arn.region != "" && first.arn.region == "" {
        later.arn.region = String::new();
    }
    *first == later
}

fn check_duplicate_queues(queues: &[Queue]) -> Result<()> {
    for (i, q1) in queues.iter().enumerate() {
        if queues[i + 1..].iter().any(|q2| is_duplicate_queue(q1, q2)) {
            return Err(ErrDuplicateQueueConfiguration { queue: q1.clone() }.into());
        }
    }
    Ok(())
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
