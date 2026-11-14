//! PORT OF go-src/cmd/bucket-lifecycle-incomplete.go (174 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context;
use crate::vendor::fmt;
use std::sync::atomic::AtomicI64;
use crate::internal::bucket::lifecycle;
use crate::internal::event;

// An ILM expiry attempt that ends without removing what it addressed is
// incomplete: the rule no longer applied when it was checked again under the
// object lock, Object Lock protects the version, the history needed to decide
// could not be read, or another error. It is counted by reason, traced with
// the reason, and, unless it was refused, audited and logged. It never sends
// a removal notification: what it addressed is still there.
//
// An expiry of all versions of a key can also be refused because a version
// is in a remote tier, or because the latest version changed since a batch
// matched it, and it can stop at its budget after it removed some versions.
pub const ilmIncompleteNotApplicable: &str = "not_applicable";
pub const ilmIncompleteLocked: &str = "locked";
pub const ilmIncompleteHistoryUnavailable: &str = "history_unavailable";
pub const ilmIncompleteError: &str = "error";
pub const ilmIncompleteTierUnsupported: &str = "tier_unsupported";
pub const ilmIncompleteBudget: &str = "budget";
pub const ilmIncompleteChanged: &str = "changed";
// ilmIncompleteTierSkipped counts the scanner's observations of a key
// whose expiry of all versions it did not queue, because a version it
// holds is in a remote tier and the purge would refuse it. Each drive's
// scanner of the key observes it, once per cycle.
pub const ilmIncompleteTierSkipped: &str = "tier_unsupported_skipped";

// ilmIncompleteReasons are the reasons expiry_incomplete_total counts, a
// bounded set of label values.
pub static ilmIncompleteReasons: &[&str] = &[
    ilmIncompleteNotApplicable,
    ilmIncompleteLocked,
    ilmIncompleteHistoryUnavailable,
    ilmIncompleteError,
    ilmIncompleteTierUnsupported,
    ilmIncompleteBudget,
    ilmIncompleteChanged,
    ilmIncompleteTierSkipped,
];

// ilmIncompleteStats counts incomplete ILM expiries by reason.
pub struct ilmIncompleteStats {
    pub counts: HashMap<String, Arc<AtomicI64>>,
}

pub fn newILMIncompleteStats(reasons: &[&str]) -> Box<ilmIncompleteStats> {
    let mut s = Box::new(ilmIncompleteStats { counts: HashMap::with_capacity(reasons.len()) });
    for r in reasons.iter() {
        s.counts.insert(r.to_string(), Arc::new(AtomicI64::new(0)));
    }
    return s;
}

impl ilmIncompleteStats {
    pub fn add(&self, reason: &str) {
        if let Some(c) = self.counts.get(reason) {
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    // snapshot returns the counts by reason.
    pub fn snapshot(&self) -> HashMap<String, i64> {
        let mut out: HashMap<String, i64> = HashMap::with_capacity(self.counts.len());
        for (r, c) in self.counts.iter() {
            out.insert(r.clone(), c.load(std::sync::atomic::Ordering::SeqCst));
        }
        return out;
    }
}

pub static globalILMIncomplete: once_cell::sync::Lazy<Box<ilmIncompleteStats>> =
    once_cell::sync::Lazy::new(|| newILMIncompleteStats(ilmIncompleteReasons));

// ilmExpiryNotDone classifies the error of an ILM expiry that did not remove
// what it addressed. A version that is already gone is not counted.
pub fn ilmExpiryNotDone(err: Option<&Error>) -> (String, bool) {
    let err = match err {
        None => return ("".to_string(), false),
        Some(e) => e,
    };
    if isErrObjectNotFound(err) || isErrVersionNotFound(err) {
        return ("".to_string(), false);
    } else if crate::vendor::errors::Is(err, &errDeleteAllTiered) {
        return (ilmIncompleteTierUnsupported.to_string(), true);
    } else if crate::vendor::errors::Is(err, &errDeleteAllChanged) {
        return (ilmIncompleteChanged.to_string(), true);
    } else if crate::vendor::errors::Is(err, &errDeleteAllBudget) {
        return (ilmIncompleteBudget.to_string(), true);
    } else if crate::vendor::errors::Is(err, &errLifecycleNotApplicable) {
        return (ilmIncompleteNotApplicable.to_string(), true);
    }
    if err.downcast_ref::<ObjectLocked>().is_some() {
        return (ilmIncompleteLocked.to_string(), true);
    }
    if isErrReadQuorum(err) || isErrWriteQuorum(err) {
        return (ilmIncompleteHistoryUnavailable.to_string(), true);
    }
    return (ilmIncompleteError.to_string(), true);
}

// ilmExpiryRefused reports whether reason is a refusal, which changes
// nothing, rather than a failure.
pub fn ilmExpiryRefused(reason: &str) -> bool {
    match reason {
        ilmIncompleteNotApplicable | ilmIncompleteLocked | ilmIncompleteTierUnsupported | ilmIncompleteChanged => {
            return true;
        }
        _ => {}
    }
    return false;
}

// reportILMExpiryNotDone reports an ILM expiry of oi that ended with err. It
// reports nothing and returns false when err says the version is already
// gone; the caller reports that as it did before.
pub fn reportILMExpiryNotDone(ctx: &context::Context, oi: &ObjectInfo, lcEvent: lifecycle::Event, src: lcEventSrc, err: Option<&Error>, logID: &str, traceFn: &dyn Fn(&str, HashMap<String, String>, Option<&Error>)) -> bool {
    let (reason, counted) = ilmExpiryNotDone(err);
    if !counted {
        return false;
    }
    globalILMIncomplete.add(&reason);
    if ilmExpiryRefused(&reason) {
        traceFn(ILMExpiry, HashMap::from([("result".to_string(), "refused".to_string()), ("reason".to_string(), reason.clone()), ("version-id".to_string(), oi.VersionID.clone())]), err);
        return true;
    }
    traceFn(ILMExpiry, HashMap::from([("result".to_string(), "failed".to_string()), ("reason".to_string(), reason.clone()), ("version-id".to_string(), oi.VersionID.clone())]), err);
    let mut tags = newLifecycleAuditEvent(src, lcEvent).Tags();
    tags.insert("version-id".to_string(), oi.VersionID.clone());
    tags.insert("ilm-incomplete-reason".to_string(), reason.clone());
    let err = err.unwrap();
    auditLogInternal(ctx.clone(), AuditLogOptions {
        Event: ILMExpiry.to_string(),
        APIName: "ILMExpiry".to_string(),
        Bucket: oi.Bucket.clone(),
        Object: oi.Name.clone(),
        VersionID: oi.VersionID.clone(),
        Error: err.to_string(),
        Tags: tags,
        ..Default::default()
    });
    ilmLogOnceIf(ctx, anyhow!("ILM expiry of {}/{} ({}) not done: {}", oi.Bucket, oi.Name, oi.VersionID, err), logID, &[]);
    return true;
}

// ilmExpiryEventName is the notification of an expiry that completed. An
// expiry that addressed no version ID (Expiration of a latest version in a
// versioned or suspended bucket) and whose result is a delete marker created
// that marker, also when the marker takes the null version ID of the version
// it replaces. Any other expiry removed the version it addressed, also when
// that version was itself a delete marker.
pub fn ilmExpiryEventName(requestedVersionID: &str, result: &ObjectInfo) -> event::Name {
    if requestedVersionID == "" && result.DeleteMarker {
        return event::ObjectRemovedDeleteMarkerCreated;
    }
    return event::ObjectRemovedDelete;
}
