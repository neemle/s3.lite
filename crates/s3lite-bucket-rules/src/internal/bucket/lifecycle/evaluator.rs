//! PORT OF go-src/internal/bucket/lifecycle/evaluator.go (156 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::lifecycle::{DELETE_VERSION_ACTION, Event, Lifecycle, NONE_ACTION, ObjectOpts};
use anyhow::anyhow;
use crate::prelude::Result;

// Copyright (c) 2015-2024 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

use crate::internal::bucket::object::lock as objlock;
use crate::internal::bucket::replication;

/// Evaluator - evaluates lifecycle policy on objects for the given lifecycle
/// configuration, lock retention configuration and replication configuration.
pub struct Evaluator {
    pub policy: Lifecycle,
    pub lock_retention: Option<objlock::Retention>,
    pub repl_cfg: Option<replication::Config>,
}

/// NewEvaluator - creates a new evaluator with the given lifecycle
pub fn new_evaluator(policy: Lifecycle) -> Evaluator {
    Evaluator {
        policy,
        lock_retention: None,
        repl_cfg: None,
    }
}

impl Evaluator {
    /// WithLockRetention - sets the lock retention configuration for the evaluator
    pub fn with_lock_retention(mut self, lr: Option<objlock::Retention>) -> Evaluator {
        self.lock_retention = lr;
        self
    }

    /// WithReplicationConfig - sets the replication configuration for the evaluator
    pub fn with_replication_config(mut self, rcfg: Option<replication::Config>) -> Evaluator {
        self.repl_cfg = rcfg;
        self
    }

    /// IsPendingReplication checks if the object is pending replication.
    pub fn is_pending_replication(&self, object: &ObjectOpts) -> bool {
        let Some(repl_cfg) = &self.repl_cfg else {
            return false;
        };
        if repl_cfg.has_active_rules(&object.name, true) && !object.version_purge_status.empty() {
            return true;
        }

        false
    }

    /// IsObjectLocked checks if it is appropriate to remove an
    /// object according to locking configuration when this is lifecycle/ bucket quota asking.
    /// (copied over from enforceRetentionForDeletion)
    pub fn is_object_locked(&self, object: &ObjectOpts) -> bool {
        self.is_object_locked_with_clock(object, &objlock::utc_now_ntp)
    }

    pub(super) fn is_object_locked_with_clock(&self, object: &ObjectOpts, clock: &dyn Fn() -> Result<Timestamp>) -> bool {
        let _lock_retention = match &self.lock_retention {
            Some(lr) if lr.lock_enabled => lr,
            _ => return false,
        };

        if object.delete_marker {
            return false;
        }

        let lhold = objlock::get_object_legal_hold_meta(&object.user_defined);
        if lhold.status.valid() && lhold.status == *objlock::LEGAL_HOLD_ON {
            return true;
        }

        let ret = objlock::get_object_retention_meta(&object.user_defined);
        if ret.mode.valid() {
            let now = match clock() {
                Ok(now) => now,
                Err(_err) => {
                    // it is safe to assume that the object is locked when
                    // we can't get the current time
                    return true;
                }
            };
            if ret.retain_until_date.time.is_some_and(|retain_until| retain_until > now) {
                return true;
            }
        }
        false
    }

    /// eval will return a lifecycle event for each object in objs for a given time.
    pub fn eval(&self, objs: &[ObjectOpts], now: Timestamp) -> Vec<Event> {
        let mut events: Vec<Event> = vec![Event::default(); objs.len()];
        let mut newer_noncurrent_versions: isize = 0;
        for (i, object) in objs.iter().enumerate() {
            let mut event = self.policy.eval(object, now, newer_noncurrent_versions);
            // Skip if bucket has object locking enabled; To prevent the
            // possibility of violating an object retention on one of the
            // noncurrent versions of this object.
            if event.action.delete_all() && !self.lock_retention.as_ref().is_some_and(|lr| lr.lock_enabled) {
                // No need to evaluate remaining versions' lifecycle
                // events after DeleteAllVersionsAction*
                events[i] = event;
                break;
            }
            if event.action.delete_all() {
                event = Event::default();
            } else if event.action.delete_versioned() {
                event = self.guard_version_delete(object, event);
            }
            // a noncurrent version that will not be expired is spared
            if !object.is_latest && event.action != DELETE_VERSION_ACTION {
                newer_noncurrent_versions += 1;
            }
            events[i] = event;
        }
        events
    }

    /// The no-op event instead of `event` when deleting this version must not happen.
    fn guard_version_delete(&self, object: &ObjectOpts, mut event: Event) -> Event {
        // Defensive code, should never happen
        if object.version_id.is_empty() {
            event.action = NONE_ACTION;
        }
        if self.is_object_locked(object) || self.is_pending_replication(object) {
            return Event::default();
        }
        event
    }
    /// Eval will return a lifecycle event for each object in objs
    pub fn evaluate(&self, objs: &[ObjectOpts]) -> Result<Vec<Event>> {
        self.evaluate_at(objs, Timestamp::now())
    }

    /// Eval at the given instant (a scanner that holds a clock passes its own now).
    pub fn evaluate_at(&self, objs: &[ObjectOpts], now: Timestamp) -> Result<Vec<Event>> {
        if objs.is_empty() {
            return Ok(Vec::new());
        }
        if objs.len() as isize != objs[0].num_versions {
            return Err(anyhow!("number of versions mismatch, expected {}, got {}", objs[0].num_versions, objs.len()));
        }
        Ok(self.eval(objs, now))
    }
}
