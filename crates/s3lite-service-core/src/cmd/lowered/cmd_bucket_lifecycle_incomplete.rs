//! Items lowered out of `cmd/bucket_lifecycle_incomplete` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::ObjectLocked;
use std::sync::Arc;
use crate::cmd::DeleteAllError;
use anyhow::Error;
use std::collections::HashMap;
use crate::cmd::LifecycleError;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_read_quorum;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_types::cmd::is_err_write_quorum;
use s3lite_types::reloc::iam::snapshot;
use std::sync::atomic::AtomicI64;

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
pub const ILM_INCOMPLETE_NOT_APPLICABLE: &str = "not_applicable";

pub const ILM_INCOMPLETE_LOCKED: &str = "locked";

pub const ILM_INCOMPLETE_HISTORY_UNAVAILABLE: &str = "history_unavailable";

pub const ILM_INCOMPLETE_ERROR: &str = "error";

pub const ILM_INCOMPLETE_TIER_UNSUPPORTED: &str = "tier_unsupported";

pub const ILM_INCOMPLETE_BUDGET: &str = "budget";

pub const ILM_INCOMPLETE_CHANGED: &str = "changed";

// ilmIncompleteTierSkipped counts the scanner's observations of a key
// whose expiry of all versions it did not queue, because a version it
// holds is in a remote tier and the purge would refuse it. Each drive's
// scanner of the key observes it, once per cycle.
pub const ILM_INCOMPLETE_TIER_SKIPPED: &str = "tier_unsupported_skipped";

// ilmIncompleteReasons are the reasons expiry_incomplete_total counts, a
// bounded set of label values.
pub static ILM_INCOMPLETE_REASONS: &[&str] = &[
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
pub struct IlmIncompleteStats {
    pub counts: HashMap<String, Arc<AtomicI64>>,
}

pub fn new_ilm_incomplete_stats(reasons: &[&str]) -> Box<IlmIncompleteStats> {
    let counts = reasons.iter().map(|reason| (reason.to_string(), Arc::new(AtomicI64::new(0)))).collect();
    Box::new(IlmIncompleteStats { counts })
}

impl IlmIncompleteStats {
    pub fn add(&self, reason: &str) {
        if let Some(counter) = self.counts.get(reason) {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    // snapshot returns the counts by reason.
    pub fn snapshot(&self) -> HashMap<String, i64> {
        self.counts.iter().map(|(reason, counter)| (reason.clone(), counter.load(std::sync::atomic::Ordering::SeqCst))).collect()
    }
}

// ilmExpiryNotDone classifies the error of an ILM expiry that did not remove
// what it addressed. A version that is already gone is not counted.
pub fn ilm_expiry_not_done(err: Option<&Error>) -> (String, bool) {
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
