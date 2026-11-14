//! PORT OF go-src/cmd/bucket-lifecycle-audit.go (93 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::strconv;
use crate::internal::bucket::lifecycle;

//go:generate stringer -type lcEventSrc -trimprefix lcEventSrc_ $GOFILE
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct lcEventSrc(pub u8);

//nolint:staticcheck,revive // Underscores are used here to indicate where common prefix ends and the enumeration name begins
pub const lcEventSrc_None: lcEventSrc = lcEventSrc(0);
pub const lcEventSrc_Heal: lcEventSrc = lcEventSrc(1);
pub const lcEventSrc_Scanner: lcEventSrc = lcEventSrc(2);
pub const lcEventSrc_Decom: lcEventSrc = lcEventSrc(3);
pub const lcEventSrc_Rebal: lcEventSrc = lcEventSrc(4);
pub const lcEventSrc_s3HeadObject: lcEventSrc = lcEventSrc(5);
pub const lcEventSrc_s3GetObject: lcEventSrc = lcEventSrc(6);
pub const lcEventSrc_s3ListObjects: lcEventSrc = lcEventSrc(7);
pub const lcEventSrc_s3PutObject: lcEventSrc = lcEventSrc(8);
pub const lcEventSrc_s3CopyObject: lcEventSrc = lcEventSrc(9);
pub const lcEventSrc_s3CompleteMultipartUpload: lcEventSrc = lcEventSrc(10);

//revive:enable:var-naming
#[derive(Debug, Clone, Default)]
pub struct lcAuditEvent {
    // embedded lifecycle.Event
    pub Event: lifecycle::Event,
    pub source: lcEventSrc,
}

impl std::ops::Deref for lcAuditEvent {
    type Target = lifecycle::Event;
    fn deref(&self) -> &lifecycle::Event {
        &self.Event
    }
}

impl lcAuditEvent {
    pub fn Tags(&self) -> HashMap<String, String> {
        let event = &self.Event;
        let src = self.source;
        const ilmSrc: &str = "ilm-src";
        const ilmAction: &str = "ilm-action";
        const ilmDue: &str = "ilm-due";
        const ilmRuleID: &str = "ilm-rule-id";
        const ilmTier: &str = "ilm-tier";
        const ilmNewerNoncurrentVersions: &str = "ilm-newer-noncurrent-versions";
        const ilmNoncurrentDays: &str = "ilm-noncurrent-days";
        let mut tags: HashMap<String, String> = HashMap::with_capacity(5);
        if src > lcEventSrc_None {
            tags.insert(ilmSrc.to_string(), src.String());
        }
        tags.insert(ilmAction.to_string(), event.Action.String());
        tags.insert(ilmRuleID.to_string(), event.RuleID.clone());

        if !event.Due.IsZero() {
            tags.insert(ilmDue.to_string(), event.Due.Format(iso8601Format));
        }

        // rule with Transition/NoncurrentVersionTransition in effect
        if event.StorageClass != "" {
            tags.insert(ilmTier.to_string(), event.StorageClass.clone());
        }

        // rule with NewernoncurrentVersions in effect
        if event.NewerNoncurrentVersions > 0 {
            tags.insert(ilmNewerNoncurrentVersions.to_string(), strconv::Itoa(event.NewerNoncurrentVersions as i64));
        }
        if event.NoncurrentDays > 0 {
            tags.insert(ilmNoncurrentDays.to_string(), strconv::Itoa(event.NoncurrentDays as i64));
        }
        return tags;
    }
}

pub fn newLifecycleAuditEvent(src: lcEventSrc, event: lifecycle::Event) -> lcAuditEvent {
    return lcAuditEvent {
        Event: event,
        source: src,
    };
}
