//! PORT OF go-src/internal/bucket/lifecycle/evaluator.go (156 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};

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
    pub lockRetention: Option<objlock::Retention>,
    pub replCfg: Option<replication::Config>,
}

/// NewEvaluator - creates a new evaluator with the given lifecycle
pub fn NewEvaluator(policy: Lifecycle) -> Evaluator {
    Evaluator {
        policy,
        lockRetention: None,
        replCfg: None,
    }
}

impl Evaluator {
    /// WithLockRetention - sets the lock retention configuration for the evaluator
    pub fn WithLockRetention(mut self, lr: Option<objlock::Retention>) -> Evaluator {
        self.lockRetention = lr;
        self
    }

    /// WithReplicationConfig - sets the replication configuration for the evaluator
    pub fn WithReplicationConfig(mut self, rcfg: Option<replication::Config>) -> Evaluator {
        self.replCfg = rcfg;
        self
    }

    /// IsPendingReplication checks if the object is pending replication.
    pub fn IsPendingReplication(&self, obj: &ObjectOpts) -> bool {
        let replCfg = match &self.replCfg {
            None => return false,
            Some(c) => c,
        };
        if replCfg.HasActiveRules(&obj.Name, true) && !obj.VersionPurgeStatus.Empty() {
            return true;
        }

        false
    }

    /// IsObjectLocked checks if it is appropriate to remove an
    /// object according to locking configuration when this is lifecycle/ bucket quota asking.
    /// (copied over from enforceRetentionForDeletion)
    pub fn IsObjectLocked(&self, obj: &ObjectOpts) -> bool {
        let lockRetention = match &self.lockRetention {
            Some(lr) if lr.LockEnabled => lr,
            _ => return false,
        };

        if obj.DeleteMarker {
            return false;
        }

        let lhold = objlock::GetObjectLegalHoldMeta(&obj.UserDefined);
        if lhold.Status.Valid() && lhold.Status == *objlock::LegalHoldOn {
            return true;
        }

        let ret = objlock::GetObjectRetentionMeta(&obj.UserDefined).clone();
        if ret.Mode.Valid() && (ret.Mode == *objlock::RetCompliance || ret.Mode == *objlock::RetGovernance) {
            let t = match objlock::UTCNowNTP() {
                Ok(t) => t,
                Err(err) => {
                    // it is safe to assume that the object is locked when
                    // we can't get the current time
                    return true;
                }
            };
            if ret.RetainUntilDate.Time.map_or(false, |d| d > t) {
                return true;
            }
        }
        false
    }

    /// eval will return a lifecycle event for each object in objs for a given time.
    pub fn eval(&self, objs: &[ObjectOpts], now: crate::domain::kernel::gotime::Time) -> Vec<Event> {
        let mut events: Vec<Event> = vec![Event::default(); objs.len()];
        let mut newerNoncurrentVersions: isize = 0;
        'loop_: for (i, obj) in objs.iter().enumerate() {
            let mut event = self.policy.eval(obj, now, newerNoncurrentVersions);
            match event.Action {
                DeleteAllVersionsAction | DelMarkerDeleteAllVersionsAction => {
                    // Skip if bucket has object locking enabled; To prevent the
                    // possibility of violating an object retention on one of the
                    // noncurrent versions of this object.
                    if self.lockRetention.as_ref().map_or(false, |lr| lr.LockEnabled) {
                        event = Event::default();
                    } else {
                        // No need to evaluate remaining versions' lifecycle
                        // events after DeleteAllVersionsAction*
                        events[i] = event;
                        break 'loop_;
                    }
                }

                DeleteVersionAction | DeleteRestoredVersionAction => {
                    // Defensive code, should never happen
                    if obj.VersionID == "" {
                        event.Action = NoneAction;
                    }
                    if self.IsObjectLocked(obj) {
                        event = Event::default();
                    }

                    if self.IsPendingReplication(obj) {
                        event = Event::default();
                    }
                }
                _ => {}
            }
            if !obj.IsLatest {
                match event.Action {
                    DeleteVersionAction => {
                        // this noncurrent version will be expired, nothing to add
                    }
                    _ => {
                        // this noncurrent version will be spared
                        newerNoncurrentVersions += 1;
                    }
                }
            }
            events[i] = event;
        }
        events
    }

    /// Eval will return a lifecycle event for each object in objs
    pub fn Eval(&self, objs: &[ObjectOpts]) -> Result<Vec<Event>> {
        if objs.len() == 0 {
            return Ok(Vec::new());
        }
        if objs.len() as isize != objs[0].NumVersions {
            return Err(anyhow!("number of versions mismatch, expected {}, got {}", objs[0].NumVersions, objs.len()));
        }
        Ok(self.eval(objs, crate::domain::kernel::gotime::Now()))
    }
}
