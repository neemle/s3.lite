use s3lite_xmlio as xml;
use s3lite_bucket_rules::internal::bucket::encryption as sse;
use s3lite_http::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_kernel::domain::kernel::amztime;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_s3client::pkg::tags;
use s3lite_s3select::internal::s3select;
use crate::reloc::ilm::constants::LC_EVENT_SRC_NONE;
use crate::reloc::ilm::lc_event_src::LcEventSrc;

//revive:enable:var-naming
#[derive(Debug, Clone, Default)]
pub struct LcAuditEvent {
    // embedded lifecycle.Event
    pub event: lifecycle::Event,
    pub source: LcEventSrc,
}

impl std::ops::Deref for LcAuditEvent {
    type Target = lifecycle::Event;
    fn deref(&self) -> &lifecycle::Event {
        &self.event
    }
}

impl LcAuditEvent {
pub fn tags(&self) -> HashMap<String, String> {
        let event = &self.event;
        let src = self.source;
        const ILM_SRC: &str = "ilm-src";
        const ILM_ACTION: &str = "ilm-action";
        const ILM_DUE: &str = "ilm-due";
        const ILM_RULE_ID: &str = "ilm-rule-id";
        const ILM_TIER: &str = "ilm-tier";
        const ILM_NEWER_NONCURRENT_VERSIONS: &str = "ilm-newer-noncurrent-versions";
        const ILM_NONCURRENT_DAYS: &str = "ilm-noncurrent-days";
        let mut tags: HashMap<String, String> = HashMap::with_capacity(5);
        if src > LC_EVENT_SRC_NONE {
            tags.insert(ILM_SRC.to_string(), src.string());
        }
        tags.insert(ILM_ACTION.to_string(), event.action.string());
        tags.insert(ILM_RULE_ID.to_string(), event.rule_id.clone());

        if !event.due.is_zero() {
            tags.insert(ILM_DUE.to_string(), event.due.format("%Y%m%dT%H%M%SZ").to_string());
        }

        // rule with Transition/NoncurrentVersionTransition in effect
        if event.storage_class != "" {
            tags.insert(ILM_TIER.to_string(), event.storage_class.clone());
        }

        // rule with NewernoncurrentVersions in effect
        if event.newer_noncurrent_versions > 0 {
            tags.insert(ILM_NEWER_NONCURRENT_VERSIONS.to_string(), (event.newer_noncurrent_versions as i64).to_string());
        }
        if event.noncurrent_days > 0 {
            tags.insert(ILM_NONCURRENT_DAYS.to_string(), (event.noncurrent_days as i64).to_string());
        }
        tags
    }
}
