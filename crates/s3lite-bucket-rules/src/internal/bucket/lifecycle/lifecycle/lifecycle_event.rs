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
use crate::internal::bucket::lifecycle::lifecycle::earliest_event::expected_expiry_time;
use crate::internal::bucket::lifecycle::lifecycle::constants::{DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_RESTORED_ACTION, DELETE_RESTORED_VERSION_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION, TRANSITION_ACTION, TRANSITION_COMPLETE, TRANSITION_VERSION_ACTION};
use crate::internal::bucket::lifecycle::lifecycle::action::Action;
use crate::internal::bucket::lifecycle::lifecycle::lifecycle::Lifecycle;
use crate::internal::bucket::lifecycle::lifecycle::event::Event;
use crate::internal::bucket::lifecycle::lifecycle::eval_ctx::EvalCtx;
use crate::internal::bucket::lifecycle::lifecycle::rule_flow::RuleFlow;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)





pub(crate) fn err_lifecycle_too_many_rules() -> anyhow::Error {
    errorf("Lifecycle configuration allows a maximum of 1000 rules".to_string())
}

pub(crate) fn err_lifecycle_no_rule() -> anyhow::Error {
    errorf("Lifecycle configuration should have at least one rule".to_string())
}

pub(crate) fn err_lifecycle_duplicate_id() -> anyhow::Error {
    errorf("Rule ID must be unique. Found same ID for more than one rule".to_string())
}

pub(crate) fn err_xml_not_well_formed() -> anyhow::Error {
    errorf("The XML you provided was not well-formed or did not validate against our published schema".to_string())
}

pub(crate) fn err_lifecycle_bucket_locked() -> anyhow::Error {
    errorf("ExpiredObjectAllVersions element and DelMarkerExpiration action cannot be used on an object locked bucket".to_string())
}

/// Go zero time.Time{} (0001-01-01T00:00:00Z)
pub fn zero_time() -> Timestamp {
    Timestamp::zero()
}

/// time.Time.IsZero
pub fn is_zero_time(timestamp: &Timestamp) -> bool {
    *timestamp == zero_time()
}

/// Whether `rule` can apply below or at `prefix`; a rule that cannot is skipped.
pub(super) fn rule_covers_prefix(rule: &Rule, prefix: &str) -> bool {
    let rule_prefix = rule.get_prefix();
    if prefix.is_empty() || rule_prefix.is_empty() {
        return true;
    }
    prefix.starts_with(&rule_prefix) || rule_prefix.starts_with(prefix)
}

/// Whether `rule` has any action that is in force now.
pub(super) fn rule_is_active(rule: &Rule) -> bool {
    rule.noncurrent_version_expiration.noncurrent_days.0 > 0
        || rule.noncurrent_version_expiration.newer_noncurrent_versions > 0
        || !rule.noncurrent_version_transition.is_null()
        || (!rule.expiration.is_date_null() && rule.expiration.date.time < Timestamp::now())
        || !rule.expiration.is_days_null()
        || rule.expiration.delete_marker.val
        || !rule.del_marker_expiration.empty()
        || (!rule.transition.is_date_null() && rule.transition.date.time < Timestamp::now())
        // this allows for Transition.Days to be zero.
        || !rule.transition.is_null()
}

// ParseLifecycleConfigWithID - parses for a Lifecycle config and assigns
/// unique id to rules with empty ID.
pub fn parse_lifecycle_config_with_id<R: Read>(reader: R) -> Result<Lifecycle> {
    let mut lc = Lifecycle::default();
    xml_new_decoder(reader).decode_value(&mut lc)?;
    // assign a unique id for rules with empty ID
    for i in 0..lc.rules.len() {
        if lc.rules[i].id == "" {
            lc.rules[i].id = uuid::Uuid::new_v4().to_string();
        }
    }
    Ok(lc)
}

/// ParseLifecycleConfig - parses data in given reader to Lifecycle.
pub fn parse_lifecycle_config<R: Read>(reader: R) -> Result<Lifecycle> {
    let mut lc = Lifecycle::default();
    xml_new_decoder(reader).decode_value(&mut lc)?;
    Ok(lc)
}

/// Whether an action due at `due` is ready at `now`; a zero `now` asks for the upcoming event.
fn is_due(now: Timestamp, due: Timestamp) -> bool {
    is_zero_time(&now) || now > due
}

/// An event of `action` caused by `rule`, due at `due`.
fn rule_event(action: Action, rule: &Rule, due: Timestamp) -> Event {
    Event { action: action, rule_id: rule.id.clone(), due: due, ..Default::default() }
}

/// Whether `action` removes data (as opposed to transitioning it).
fn is_expiry_action(action: Action) -> bool {
    matches!(action, DELETE_ALL_VERSIONS_ACTION | DEL_MARKER_DELETE_ALL_VERSIONS_ACTION | DELETE_ACTION | DELETE_VERSION_ACTION)
}

pub(super) fn restored_expiry_event(ctx: &EvalCtx) -> Option<Event> {
    let object = ctx.obj;
    let expired = !is_zero_time(&object.restore_expires) && ctx.now > object.restore_expires;
    let action = if object.is_latest { DELETE_RESTORED_ACTION } else { DELETE_RESTORED_VERSION_ACTION };
    expired.then(|| Event { action: action, due: ctx.now, ..Default::default() })
}

/// Collects the events `rule` triggers for the object into `events`.
pub(super) fn collect_rule_events(rule: &Rule, ctx: &EvalCtx, events: &mut Vec<Event>) -> RuleFlow {
    let object = ctx.obj;
    if object.expired_object_delete_marker()
        && let Some(event) = expired_delete_marker_event(rule, ctx)
    {
        events.push(event);
        // No other conflicting actions apply to an expired object delete marker
        return RuleFlow::Stop;
    }

    if object.is_latest && object.delete_marker && !rule.del_marker_expiration.empty() {
        events.extend(del_marker_expiration_event(rule, ctx));
        // No other conflicting actions in this rule can apply to an object with current version as DEL marker
        // Note: There could be other rules with earlier expiration which need to be considered.
        // See TestDelMarkerExpiration
        return RuleFlow::Next;
    }

    events.extend(noncurrent_expiration_event(rule, ctx));
    events.extend(noncurrent_transition_event(rule, ctx));

    // Remove the object or simply add a delete marker (once) in a versioned bucket
    if object.is_latest && !object.delete_marker {
        events.extend(current_expiration_event(rule, ctx));
        events.extend(current_transition_event(rule, ctx));
    }
    RuleFlow::Next
}

fn expired_delete_marker_event(rule: &Rule, ctx: &EvalCtx) -> Option<Event> {
    if rule.expiration.delete_marker.val {
        // Indicates whether s3.lite will remove a delete marker with no noncurrent versions.
        // Only latest marker is removed. If set to true, the delete marker will be expired;
        // if set to false the policy takes no action. This cannot be specified with Days or
        // Date in a Lifecycle Expiration Policy.
        return Some(rule_event(DELETE_VERSION_ACTION, rule, ctx.now));
    }
    if rule.expiration.is_days_null() {
        return None;
    }
    // Specifying the Days tag will automatically perform ExpiredObjectDeleteMarker cleanup
    // once delete markers are old enough to satisfy the age criteria.
    // https://docs.aws.amazon.com/AmazonS3/latest/userguide/lifecycle-configuration-examples.html
    let expected_expiry = expected_expiry_time(ctx.obj.mod_time, rule.expiration.days.0);
    is_due(ctx.now, expected_expiry).then(|| rule_event(DELETE_VERSION_ACTION, rule, expected_expiry))
}

fn del_marker_expiration_event(rule: &Rule, ctx: &EvalCtx) -> Option<Event> {
    let due = rule.del_marker_expiration.next_due(ctx.obj);
    is_due(ctx.now, due).then(|| rule_event(DEL_MARKER_DELETE_ALL_VERSIONS_ACTION, rule, due))
}

fn noncurrent_expiration_event(rule: &Rule, ctx: &EvalCtx) -> Option<Event> {
    let expiration = &rule.noncurrent_version_expiration;
    if ctx.obj.is_latest || !expiration.set {
        return None;
    }
    let retained_enough =
        expiration.newer_noncurrent_versions == 0 || ctx.remaining_versions >= expiration.newer_noncurrent_versions;
    let expected_expiry = expected_expiry_time(ctx.obj.successor_mod_time, expiration.noncurrent_days.0);
    let old_enough = is_due(ctx.now, expected_expiry);
    // > For the deletion to occur, both the <NoncurrentDays> and the <NewerNoncurrentVersions> values must be exceeded.
    // ref: https://docs.aws.amazon.com/AmazonS3/latest/dev/intro-lifecycle-rules.html#intro-lifecycle-rules-actions
    (retained_enough && old_enough).then(|| rule_event(DELETE_VERSION_ACTION, rule, expected_expiry))
}

fn noncurrent_transition_event(rule: &Rule, ctx: &EvalCtx) -> Option<Event> {
    let object = ctx.obj;
    if object.is_latest
        || rule.noncurrent_version_transition.is_null()
        || object.delete_marker
        || object.transition_status == TRANSITION_COMPLETE
    {
        return None;
    }
    // Non current versions should be transitioned if their age exceeds non current days configuration
    // https://docs.aws.amazon.com/AmazonS3/latest/dev/intro-lifecycle-rules.html#intro-lifecycle-rules-actions
    let due = rule.noncurrent_version_transition.next_due(object);
    is_due(ctx.now, due).then(|| Event {
        storage_class: rule.noncurrent_version_transition.storage_class.clone(),
        ..rule_event(TRANSITION_VERSION_ACTION, rule, due)
    })
}

fn current_expiration_event(rule: &Rule, ctx: &EvalCtx) -> Option<Event> {
    let expiration = &rule.expiration;
    if !expiration.is_date_null() {
        let date = expiration.date.time;
        return is_due(ctx.now, date).then(|| rule_event(DELETE_ACTION, rule, date));
    }
    if expiration.is_days_null() {
        return None;
    }
    let expected_expiry = expected_expiry_time(ctx.obj.mod_time, expiration.days.0);
    if !is_due(ctx.now, expected_expiry) {
        return None;
    }
    // DeleteAll expires all versions of this object once the latest object is old enough.
    // This is a s3.lite only extension.
    let action = if expiration.delete_all.val { DELETE_ALL_VERSIONS_ACTION } else { DELETE_ACTION };
    Some(rule_event(action, rule, expected_expiry))
}

fn current_transition_event(rule: &Rule, ctx: &EvalCtx) -> Option<Event> {
    if ctx.obj.transition_status == TRANSITION_COMPLETE {
        return None;
    }
    let due = rule.transition.next_due(ctx.obj)?;
    is_due(ctx.now, due).then(|| Event {
        storage_class: rule.transition.storage_class.clone(),
        ..rule_event(TRANSITION_ACTION, rule, due)
    })
}

/// Comparator of the lifecycle events: expiration first when both are due, otherwise the earlier one.
pub(super) fn event_order(now: Timestamp, left: &Event, right: &Event) -> i32 {
    // Prefer Expiration over Transition for both current
    // and noncurrent versions when,
    // - now is past the expected time to action
    // - expected time to action is the same for both actions
    if (now > left.due && now > right.due) || left.due == right.due {
        if is_expiry_action(left.action) {
            return -1;
        }
        if is_expiry_action(right.action) {
            return 1;
        }
        return -1;
    }

    // Prefer earlier occurring event
    if left.due < right.due { -1 } else { 1 }
}
