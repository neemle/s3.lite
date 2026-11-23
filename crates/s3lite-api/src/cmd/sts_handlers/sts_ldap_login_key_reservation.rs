use crate::prelude::*;
use s3lite_time::Timestamp;
use crate::cmd::sts_handlers::StsLDAPLoginKeyLimiterSet;

pub(crate) struct StsLDAPLoginKeyReservation {
    pub set: Arc<StsLDAPLoginKeyLimiterSet>,
    pub entry: String, // key of the *stsLDAPLoginKeyLimiter in set.entries
    pub finalized: bool,
}

impl StsLDAPLoginKeyReservation {
pub(crate) fn commit_at(&mut self, now: Timestamp) {
        self.finalize(now, false);
    }

pub(crate) fn cancel_at(&mut self, now: Timestamp) {
        self.finalize(now, true);
    }

pub(crate) fn finalize(&mut self, now: Timestamp, refund: bool) {
        // r == nil is unrepresentable here

        let mut inner = self.set.mu.lock();

        if self.finalized {
            return;
        }

        // The cleanup keeps every entry with a reservation in flight.
        let entry = inner.entries.get_mut(&self.entry).expect("an entry with a reservation in flight is never cleaned up");
        self.set.refill_locked(now, entry);
        entry.last_seen = now;
        entry.in_flight -= 1;
        if refund {
            entry.tokens = (entry.tokens + 1.0).min(self.set.max_tokens_locked(entry));
        }

        self.finalized = true;
    }
}
