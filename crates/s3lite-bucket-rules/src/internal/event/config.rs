//! PORT OF go-src/internal/event/config.go (326 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::collections::HashSet as StringSet; // stands in for S3 client set.StringSet

// ValidateFilterRuleValue - checks if given value is filter rule value or not.
pub fn ValidateFilterRuleValue(value: &str) -> Result<()> {
    for segment in value.split('/') {
        if segment == "." || segment == ".." {
            return Err(ErrInvalidFilterValue { FilterValue: value.to_string() }.into());
        }
    }

    // utf8.ValidString is always true for a Rust &str
    if value.len() <= 1024 && !value.contains('\\') {
        return Ok(());
    }

    Err(ErrInvalidFilterValue { FilterValue: value.to_string() }.into())
}

// FilterRule - represents elements inside <FilterRule>...</FilterRule>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterRule {
    #[serde(rename = "Name")]
    pub Name: String,
    #[serde(rename = "Value")]
    pub Value: String,
}

impl FilterRule {
    pub fn isEmpty(&self) -> bool {
        self.Name == "" && self.Value == ""
    }

    // MarshalXML implements a custom marshaller to support `omitempty` feature.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element as a string (None when empty).
    pub fn MarshalXML(&self, start: &str) -> Result<Option<String>> {
        if self.isEmpty() {
            return Ok(None);
        }
        // type filterRuleWrapper FilterRule
        Ok(Some(quick_xml::se::to_string_with_root(start, self)?))
    }

    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the element's XML text.
    pub fn UnmarshalXML(&mut self, xml: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type filterRule FilterRule
        let rule: FilterRule = quick_xml::de::from_str(xml)?;

        if rule.Name != "prefix" && rule.Name != "suffix" {
            return Err(ErrInvalidFilterName { FilterName: rule.Name.clone() }.into());
        }

        ValidateFilterRuleValue(&self.Value)?;

        *self = rule;

        Ok(())
    }
}

// FilterRuleList - represents multiple <FilterRule>...</FilterRule>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterRuleList {
    #[serde(rename = "FilterRule", default, skip_serializing_if = "Vec::is_empty")]
    pub Rules: Vec<FilterRule>,
}

impl FilterRuleList {
    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the element's XML text.
    pub fn UnmarshalXML(&mut self, xml: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type filterRuleList FilterRuleList
        let rules: FilterRuleList = quick_xml::de::from_str(xml)?;

        // FilterRuleList must have only one prefix and/or suffix.
        let mut nameSet: StringSet<String> = StringSet::new();
        for rule in rules.Rules.iter() {
            if nameSet.contains(&rule.Name) {
                if rule.Name == "prefix" {
                    return Err(ErrFilterNamePrefix {}.into());
                }

                return Err(ErrFilterNameSuffix {}.into());
            }

            nameSet.insert(rule.Name.clone());
        }

        *self = rules;
        Ok(())
    }

    pub fn isEmpty(&self) -> bool {
        self.Rules.len() == 0
    }

    // Pattern - returns pattern using prefix and suffix values.
    pub fn Pattern(&self) -> String {
        let mut prefix = String::new();
        let mut suffix = String::new();

        for rule in self.Rules.iter() {
            match rule.Name.as_str() {
                "prefix" => {
                    prefix = rule.Value.clone();
                }
                "suffix" => {
                    suffix = rule.Value.clone();
                }
                _ => {}
            }
        }

        NewPattern(&prefix, &suffix)
    }
}

// S3Key - represents elements inside <S3Key>...</S3Key>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct S3Key {
    #[serde(rename = "S3Key", default)]
    pub RuleList: FilterRuleList,
}

impl S3Key {
    // MarshalXML implements a custom marshaller to support `omitempty` feature.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element as a string (None when empty).
    pub fn MarshalXML(&self, start: &str) -> Result<Option<String>> {
        if self.RuleList.isEmpty() {
            return Ok(None);
        }
        // type s3KeyWrapper S3Key
        Ok(Some(quick_xml::se::to_string_with_root(start, self)?))
    }
}

// common - represents common elements inside <QueueConfiguration>, <CloudFunctionConfiguration>
// and <TopicConfiguration>
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct common {
    #[serde(rename = "Id", default)]
    pub ID: String,
    #[serde(rename = "Filter", default, skip_serializing_if = "S3Key_isEmpty")]
    pub Filter: S3Key,
    #[serde(rename = "Event", default)]
    pub Events: Vec<Name>,
}

// S3Key.MarshalXML writes nothing for an empty rule list, so the <Filter> element is omitted.
fn S3Key_isEmpty(k: &S3Key) -> bool {
    k.RuleList.isEmpty()
}

// Queue - represents elements inside <QueueConfiguration>
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Queue {
    #[serde(flatten)]
    pub common: common,
    #[serde(rename = "Queue", default)]
    pub ARN: ARN,
}

// quick-xml cannot deserialize through `#[serde(flatten)]` (lists and nested elements fail), so the embedded
// `common` struct of Go is read through this flat mirror.
#[derive(Deserialize)]
struct queueXML {
    #[serde(rename = "Id", default)]
    ID: String,
    #[serde(rename = "Filter", default)]
    Filter: S3Key,
    #[serde(rename = "Event", default)]
    Events: Vec<Name>,
    #[serde(rename = "Queue", default)]
    ARN: ARN,
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let q = queueXML::deserialize(d)?;
        Ok(Queue { common: common { ID: q.ID, Filter: q.Filter, Events: q.Events }, ARN: q.ARN })
    }
}

impl Queue {
    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the element's XML text.
    pub fn UnmarshalXML(&mut self, xml: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type queue Queue
        let parsedQueue: Queue = quick_xml::de::from_str(xml)?;

        if parsedQueue.common.Events.len() == 0 {
            return Err(anyhow!("missing event name(s)"));
        }

        let mut eventStringSet: StringSet<String> = StringSet::new();
        for eventName in parsedQueue.common.Events.iter() {
            if eventStringSet.contains(&eventName.String()) {
                return Err(ErrDuplicateEventName { EventName: eventName.clone() }.into());
            }

            eventStringSet.insert(eventName.String());
        }

        *self = parsedQueue;

        Ok(())
    }

    // Validate - checks whether queue has valid values or not.
    pub fn Validate<L: TargetLookup + ?Sized>(&self, region: &str, targetList: &L) -> Result<()> {
        if self.ARN.region == "" {
            if !targetList.Exists(&self.ARN.TargetID) {
                return Err(ErrARNNotFound { ARN: self.ARN.clone() }.into());
            }
            return Ok(());
        }

        if region != "" && self.ARN.region != region {
            return Err(ErrUnknownRegion { Region: self.ARN.region.clone() }.into());
        }

        if !targetList.Exists(&self.ARN.TargetID) {
            return Err(ErrARNNotFound { ARN: self.ARN.clone() }.into());
        }

        Ok(())
    }

    // SetRegion - sets region value to queue's ARN.
    pub fn SetRegion(&mut self, region: &str) {
        self.ARN.region = region.to_string();
    }

    // ToRulesMap - converts Queue to RulesMap
    pub fn ToRulesMap(&self) -> RulesMap {
        let pattern = self.common.Filter.RuleList.Pattern();
        NewRulesMap(&self.common.Events, &pattern, self.ARN.TargetID.clone())
    }
}

// Unused.  Available for completion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct lambda {
    #[serde(rename = "CloudFunction")]
    pub ARN: String,
}

// Unused. Available for completion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct topic {
    #[serde(rename = "Topic")]
    pub ARN: String,
}

// Config - notification configuration described in
// http://docs.aws.amazon.com/AmazonS3/latest/dev/NotificationHowTo.html
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "NotificationConfiguration")]
pub struct Config {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub XMLNS: String,
    // XMLName xml.Name `xml:"NotificationConfiguration"` -- the serde rename above
    #[serde(skip)]
    pub XMLName: String,
    #[serde(rename = "QueueConfiguration", default, skip_serializing_if = "Vec::is_empty")]
    pub QueueList: Vec<Queue>,
    #[serde(rename = "CloudFunctionConfiguration", default, skip_serializing_if = "Vec::is_empty")]
    pub LambdaList: Vec<lambda>,
    #[serde(rename = "TopicConfiguration", default, skip_serializing_if = "Vec::is_empty")]
    pub TopicList: Vec<topic>,
}

impl Config {
    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the element's XML text.
    pub fn UnmarshalXML(&mut self, xml: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type config Config
        let mut parsedConfig: Config = quick_xml::de::from_str(xml)?;

        // Go validates nested elements while decoding (FilterRule, FilterRuleList and Queue UnmarshalXML), in document order.
        for q in parsedConfig.QueueList.iter() {
            for rule in q.common.Filter.RuleList.Rules.iter() {
                if rule.Name != "prefix" && rule.Name != "suffix" {
                    return Err(ErrInvalidFilterName { FilterName: rule.Name.clone() }.into());
                }
            }
            let mut nameSet: StringSet<String> = StringSet::new();
            for rule in q.common.Filter.RuleList.Rules.iter() {
                if !nameSet.insert(rule.Name.clone()) {
                    if rule.Name == "prefix" {
                        return Err(ErrFilterNamePrefix {}.into());
                    }
                    return Err(ErrFilterNameSuffix {}.into());
                }
            }
            if q.common.Events.len() == 0 {
                return Err(anyhow!("missing event name(s)"));
            }
            let mut eventStringSet: StringSet<String> = StringSet::new();
            for eventName in q.common.Events.iter() {
                if !eventStringSet.insert(eventName.String()) {
                    return Err(ErrDuplicateEventName { EventName: eventName.clone() }.into());
                }
            }
        }

        // Empty queue list means user wants to delete the notification configuration.
        if parsedConfig.QueueList.len() > 0 {
            let n = parsedConfig.QueueList.len();
            for (i, q1) in parsedConfig.QueueList[..n - 1].iter().enumerate() {
                for q2 in parsedConfig.QueueList[i + 1..].iter() {
                    let mut q2 = q2.clone();
                    // Removes the region from ARN if server region is not set
                    if q2.ARN.region != "" && q1.ARN.region == "" {
                        q2.ARN.region = "".to_string();
                    }
                    if *q1 == q2 {
                        return Err(ErrDuplicateQueueConfiguration { Queue: q1.clone() }.into());
                    }
                }
            }
        }

        if parsedConfig.LambdaList.len() > 0 || parsedConfig.TopicList.len() > 0 {
            return Err(ErrUnsupportedConfiguration {}.into());
        }

        *self = parsedConfig;

        Ok(())
    }

    // Validate - checks whether config has valid values or not.
    pub fn Validate<L: TargetLookup + ?Sized>(&self, region: &str, targetList: &L) -> Result<()> {
        for queue in self.QueueList.iter() {
            queue.Validate(region, targetList)?;
        }

        Ok(())
    }

    // SetRegion - sets region to all queue configuration.
    pub fn SetRegion(&mut self, region: &str) {
        for i in 0..self.QueueList.len() {
            self.QueueList[i].SetRegion(region);
        }
    }

    // ToRulesMap - converts all queue configuration to RulesMap.
    pub fn ToRulesMap(&self) -> RulesMap {
        let mut rulesMap: RulesMap = RulesMap::new();

        for queue in self.QueueList.iter() {
            rulesMap.Add(queue.ToRulesMap());
        }

        rulesMap
    }
}

// ParseConfig - parses data in reader to notification configuration.
pub fn ParseConfig<R: std::io::Read, L: TargetLookup + ?Sized>(mut reader: R, region: &str, targetList: &L) -> Result<Config> {
    let mut config: Config = Config::default();

    let mut buf = String::new();
    reader.read_to_string(&mut buf)?;
    config.UnmarshalXML(&buf)?;

    config.Validate(region, targetList)?;

    config.SetRegion(region);
    // If xml namespace is empty, set a default value before returning.
    if config.XMLNS == "" {
        config.XMLNS = "http://s3.amazonaws.com/doc/2006-03-01/".to_string();
    }
    Ok(config)
}
