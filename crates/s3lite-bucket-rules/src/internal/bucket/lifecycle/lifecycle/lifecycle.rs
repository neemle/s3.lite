use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_marshal, xml_new_decoder, xml_start,
};
use crate::internal::bucket::lifecycle::rule::{DISABLED, Rule};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use crate::internal::bucket::object::lock;
use crate::internal::bucket::replication;
use chrono::{TimeZone, Utc};
use crate::internal::bucket::lifecycle::lifecycle::lifecycle_event::{collect_rule_events, err_lifecycle_bucket_locked, err_lifecycle_duplicate_id, err_lifecycle_no_rule, err_lifecycle_too_many_rules, is_zero_time, parse_lifecycle_config, restored_expiry_event, rule_covers_prefix, rule_is_active, zero_time};
use crate::internal::bucket::lifecycle::lifecycle::earliest_event::{earliest_event, set_header};
use crate::internal::bucket::lifecycle::lifecycle::constants::{DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION, TRANSITION_ACTION, TRANSITION_VERSION_ACTION};
use crate::internal::bucket::lifecycle::lifecycle::object_opts::ObjectOpts;
use crate::internal::bucket::lifecycle::lifecycle::event::Event;
use crate::internal::bucket::lifecycle::lifecycle::eval_ctx::EvalCtx;
use crate::internal::bucket::lifecycle::lifecycle::rule_flow::RuleFlow;

/// Lifecycle - Configuration for bucket lifecycle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Lifecycle {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName,                         // `xml:"LifecycleConfiguration"`
    #[serde(rename = "Rules")]
    pub rules: Vec<Rule>,                          // `xml:"Rule"`
    #[serde(rename = "ExpiryUpdatedAt")]
    pub expiry_updated_at: Option<Timestamp>,    // `xml:"ExpiryUpdatedAt,omitempty"`
}

impl Lifecycle {
/// xml.Marshal(&lc): Go honours Lifecycle.MarshalXML (root `<LifecycleConfiguration>`); the serde derive does not.
    pub fn marshal_xml_bytes(&self) -> Result<Vec<u8>> {
        xml_marshal(self, "LifecycleConfiguration").map(String::into_bytes)
    }

/// xml.Unmarshal(data, &lc): Go honours Lifecycle.UnmarshalXML; the serde derive does not.
    pub fn unmarshal_xml_bytes(data: &[u8]) -> Result<Lifecycle> {
        parse_lifecycle_config(data)
    }

/// HasExpiry returns 'true' if lifecycle document has Expiry enabled.
    pub fn has_expiry(&self) -> bool {
        for rule in &self.rules {
            if !rule.expiration.is_null() || !rule.noncurrent_version_expiration.is_null() {
                return true;
            }
        }
        false
    }
}

impl XmlUnmarshaler for Lifecycle {
    /// UnmarshalXML - decodes XML data.
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start: &XmlStartElement) -> Result<()> {
        match start.name.local.as_str() {
            "LifecycleConfiguration" | "BucketLifecycleConfiguration" => {}
            _ => {
                return Err(anyhow!(
                    "expected element type <LifecycleConfiguration>/<BucketLifecycleConfiguration> but have <{}>",
                    start.name.local
                ));
            }
        }
        // Read tokens from the XML document in a stream.
        while let Some(se) = decoder.next_start() {
            self.decode_child(decoder, start, &se)?;
        }
        Ok(())
    }
}

impl Lifecycle {
/// Decodes the child element `se` of the `start` element into the configuration.
    fn decode_child(&mut self, decoder: &mut XmlDecoder, start: &XmlStartElement, se: &XmlStartElement) -> Result<()> {
        match se.name.local.as_str() {
            "Rule" => {
                let mut rule = Rule::default();
                decoder.decode_element(&mut rule, se)?;
                self.rules.push(rule);
            }
            "ExpiryUpdatedAt" => {
                let mut time = zero_time();
                decoder.decode_element(&mut time, start)?;
                self.expiry_updated_at = Some(time);
            }
            "AccessTierQuota" => {
                // Ignore the retired access-tier extension in stored configs.
                // PUT uses this parser too, so it also accepts and drops it.
                decoder.skip();
            }
            _ => {
                return Err(anyhow!("expected element type <Rule> but have <{}>", se.name.local));
            }
        }
        Ok(())
    }
}

impl XmlMarshaler for Lifecycle {
    /// default (reflection based) encoding of Lifecycle
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_start(&start);
        for rule in &self.rules {
            encoder.encode_element(rule, xml_start("Rule"));
        }
        if let Some(updated_at) = &self.expiry_updated_at {
            encoder.encode_element(&updated_at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true), xml_start("ExpiryUpdatedAt"));
        }
        encoder.encode_end(&start.name)
    }
}

impl Lifecycle {
/// HasActiveRules - returns whether lc has active rules at any level below or at prefix.
    pub fn has_active_rules(&self, prefix: &str) -> bool {
        self.rules.iter().any(|rule| rule.status != DISABLED && rule_covers_prefix(rule, prefix) && rule_is_active(rule))
    }
}

impl Lifecycle {
/// Validate - validates the lifecycle configuration
    pub fn ensure_valid(&self, lr: &lock::Retention) -> Result<()> {
        // Lifecycle config can't have more than 1000 rules
        if self.rules.len() > 1000 {
            return Err(err_lifecycle_too_many_rules());
        }
        // Lifecycle config should have at least one rule
        if self.rules.len() == 0 {
            return Err(err_lifecycle_no_rule());
        }

        // Validate all the rules in the lifecycle config
        for rule in &self.rules {
            rule.ensure_valid()?;
            if lr.lock_enabled && (rule.expiration.delete_all.val || !rule.del_marker_expiration.empty()) {
                return Err(err_lifecycle_bucket_locked());
            }
        }
        self.check_rule_i_ds_unique()
    }

/// Make sure Rule ID is unique
    fn check_rule_i_ds_unique(&self) -> Result<()> {
        for (i, rule) in self.rules.iter().enumerate() {
            if self.rules[i + 1..].iter().any(|other_rule| other_rule.id == rule.id) {
                return Err(err_lifecycle_duplicate_id());
            }
        }
        Ok(())
    }

/// FilterRules returns the rules filtered by the status, prefix and tags
    pub(crate) fn filter_rules(&self, object: &ObjectOpts) -> Vec<Rule> {
        if object.name == "" {
            return Vec::new();
        }
        let mut rules: Vec<Rule> = Vec::new();
        for rule in &self.rules {
            if rule.status == DISABLED {
                continue;
            }
            if !object.name.starts_with(&rule.get_prefix()) {
                continue;
            }
            if !rule.filter.test_tags(&object.user_tags) {
                continue;
            }
            if !object.delete_marker && !rule.filter.by_size(object.size) {
                continue;
            }
            rules.push(rule.clone());
        }
        rules
    }
}

impl Lifecycle {
/// Eval returns the lifecycle event applicable now.
    pub fn evaluate(&self, object: &ObjectOpts) -> Event {
        self.eval(object, Timestamp::now(), 0)
    }

/// eval returns the lifecycle event applicable at the given now. If now is the
    /// zero value of time.Time, it returns the upcoming lifecycle event.
    pub fn eval(&self, object: &ObjectOpts, now: Timestamp, remaining_versions: isize) -> Event {
        if is_zero_time(&object.mod_time) {
            return Event::default();
        }
        let ctx = EvalCtx { obj: object, now, remaining_versions };
        let mut events: Vec<Event> = Vec::new();

        // Handle expiry of restored object; NB Restored Objects have expiry set on
        // them as part of RestoreObject API. They aren't governed by lifecycle
        // rules.
        events.extend(restored_expiry_event(&ctx));

        for rule in self.filter_rules(object) {
            if let RuleFlow::Stop = collect_rule_events(&rule, &ctx, &mut events) {
                break;
            }
        }
        earliest_event(events, now)
    }
}

impl Lifecycle {
/// SetPredictionHeaders sets time to expiry and transition headers on w for a
    /// given obj.
    pub fn set_prediction_headers(&self, w: &mut http::HeaderMap, object: &ObjectOpts) {
        let event = self.eval(object, zero_time(), 0);
        let time_format = "%a, %d %b %Y %H:%M:%S GMT"; // http.TimeFormat
        match event.action {
            DELETE_ACTION | DELETE_VERSION_ACTION | DELETE_ALL_VERSIONS_ACTION | DEL_MARKER_DELETE_ALL_VERSIONS_ACTION => {
                let header_value = format!(r#"expiry-date="{}", rule-id="{}""#, event.due.format(time_format), event.rule_id);
                set_header(w, xhttp::AMZ_EXPIRATION, &header_value);
            }
            TRANSITION_ACTION | TRANSITION_VERSION_ACTION => {
                let header_value = format!(r#"transition-date="{}", rule-id="{}""#, event.due.format(time_format), event.rule_id);
                set_header(w, xhttp::SRV_TRANSITION, &header_value);
            }
            _ => {}
        }
    }
}
