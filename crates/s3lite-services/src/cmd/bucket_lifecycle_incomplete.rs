//! PORT OF go-src/cmd/bucket-lifecycle-incomplete.go (174 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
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
pub(crate) const ILM_INCOMPLETE_NOT_APPLICABLE: &str = "not_applicable";
pub(crate) const ILM_INCOMPLETE_LOCKED: &str = "locked";
pub(crate) const ILM_INCOMPLETE_HISTORY_UNAVAILABLE: &str = "history_unavailable";
pub(crate) const ILM_INCOMPLETE_ERROR: &str = "error";
pub(crate) const ILM_INCOMPLETE_TIER_UNSUPPORTED: &str = "tier_unsupported";
pub(crate) const ILM_INCOMPLETE_BUDGET: &str = "budget";
pub(crate) const ILM_INCOMPLETE_CHANGED: &str = "changed";
// ilmIncompleteTierSkipped counts the scanner's observations of a key
// whose expiry of all versions it did not queue, because a version it
// holds is in a remote tier and the purge would refuse it. Each drive's
// scanner of the key observes it, once per cycle.
pub(crate) const ILM_INCOMPLETE_TIER_SKIPPED: &str = "tier_unsupported_skipped";

// ilmIncompleteReasons are the reasons expiry_incomplete_total counts, a
// bounded set of label values.
pub(crate) static ILM_INCOMPLETE_REASONS: &[&str] = &[
    ILM_INCOMPLETE_NOT_APPLICABLE,
    ILM_INCOMPLETE_LOCKED,
    ILM_INCOMPLETE_HISTORY_UNAVAILABLE,
    ILM_INCOMPLETE_ERROR,
    ILM_INCOMPLETE_TIER_UNSUPPORTED,
    ILM_INCOMPLETE_BUDGET,
    ILM_INCOMPLETE_CHANGED,
    ILM_INCOMPLETE_TIER_SKIPPED,
];

// ilmIncompleteStats counts incomplete ILM expiries by reason.
pub(crate) struct IlmIncompleteStats {
    pub counts: HashMap<String, Arc<AtomicI64>>,
}

pub(crate) fn new_ilm_incomplete_stats(reasons: &[&str]) -> Box<IlmIncompleteStats> {
    let mut s = Box::new(IlmIncompleteStats { counts: HashMap::with_capacity(reasons.len()) });
    for r in reasons.iter() {
        s.counts.insert(r.to_string(), Arc::new(AtomicI64::new(0)));
    }
    s
}

impl IlmIncompleteStats {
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
        out
    }
}


// ilmExpiryNotDone classifies the error of an ILM expiry that did not remove
// what it addressed. A version that is already gone is not counted.
pub(crate) fn ilm_expiry_not_done(err: Option<&Error>) -> (String, bool) {
    let Some(err) = err else { return ("".to_string(), false) };
    if is_err_object_not_found(err) || is_err_version_not_found(err) {
        return ("".to_string(), false);
    } else if s3lite_errkit::has(err, &DeleteAllError::DeleteAllTiered) {
        return (ILM_INCOMPLETE_TIER_UNSUPPORTED.to_string(), true);
    } else if s3lite_errkit::has(err, &DeleteAllError::DeleteAllChanged) {
        return (ILM_INCOMPLETE_CHANGED.to_string(), true);
    } else if s3lite_errkit::has(err, &DeleteAllError::DeleteAllBudget) {
        return (ILM_INCOMPLETE_BUDGET.to_string(), true);
    } else if s3lite_errkit::has(err, &LifecycleError::LifecycleNotApplicable) {
        return (ILM_INCOMPLETE_NOT_APPLICABLE.to_string(), true);
    }
    if s3lite_errkit::find::<_, ObjectLocked>(&err).is_some() {
        return (ILM_INCOMPLETE_LOCKED.to_string(), true);
    }
    if is_err_read_quorum(err) || is_err_write_quorum(err) {
        return (ILM_INCOMPLETE_HISTORY_UNAVAILABLE.to_string(), true);
    }
    (ILM_INCOMPLETE_ERROR.to_string(), true)
}

// ilmExpiryRefused reports whether reason is a refusal, which changes
// nothing, rather than a failure.
pub(crate) fn ilm_expiry_refused(reason: &str) -> bool {
    match reason {
        ILM_INCOMPLETE_NOT_APPLICABLE | ILM_INCOMPLETE_LOCKED | ILM_INCOMPLETE_TIER_UNSUPPORTED | ILM_INCOMPLETE_CHANGED => {
            return true;
        }
        _ => {}
    }
    false
}

// reportILMExpiryNotDone reports an ILM expiry of oi that ended with err. It
// reports nothing and returns false when err says the version is already
// gone; the caller reports that as it did before.
pub(crate) fn report_ilm_expiry_not_done(app: &AppState, ctx: &Ctx, oi: &ObjectInfo, lc_event: lifecycle::Event, source: LcEventSrc, err: Option<&Error>, log_id: &str, trace_fn: &dyn Fn(&str, HashMap<String, String>, Option<&Error>)) -> bool {
    let (reason, counted) = ilm_expiry_not_done(err);
    if !counted {
        return false;
    }
    app.ilm.ilm_incomplete.add(&reason);
    if ilm_expiry_refused(&reason) {
        trace_fn(ILM_EXPIRY, HashMap::from([("result".to_string(), "refused".to_string()), ("reason".to_string(), reason), ("version-id".to_string(), oi.version_id.clone())]), err);
        return true;
    }
    trace_fn(ILM_EXPIRY, HashMap::from([("result".to_string(), "failed".to_string()), ("reason".to_string(), reason.clone()), ("version-id".to_string(), oi.version_id.clone())]), err);
    let mut tags = new_lifecycle_audit_event(source, lc_event).tags();
    tags.insert("version-id".to_string(), oi.version_id.clone());
    tags.insert("ilm-incomplete-reason".to_string(), reason);
    let err = err.unwrap();
    audit_log_internal(&app.rt, &ctx.clone(), AuditLogOptions {
        event: ILM_EXPIRY.to_string(),
        api_name: "ILMExpiry".to_string(),
        bucket: oi.bucket.clone(),
        object: oi.name.clone(),
        version_id: oi.version_id.clone(),
        error: err.to_string(),
        tags: tags,
        ..Default::default()
    });
    ilm_log_once_if(ctx, anyhow!("ILM expiry of {}/{} ({}) not done: {}", oi.bucket, oi.name, oi.version_id, err), log_id, &[]);
    true
}

// ilmExpiryEventName is the notification of an expiry that completed. An
// expiry that addressed no version ID (Expiration of a latest version in a
// versioned or suspended bucket) and whose result is a delete marker created
// that marker, also when the marker takes the null version ID of the version
// it replaces. Any other expiry removed the version it addressed, also when
// that version was itself a delete marker.
pub(crate) fn ilm_expiry_event_name(requested_version_id: &str, result: &ObjectInfo) -> event::Name {
    if requested_version_id.is_empty() && result.delete_marker {
        return event::OBJECT_REMOVED_DELETE_MARKER_CREATED;
    }
    event::OBJECT_REMOVED_DELETE
}
