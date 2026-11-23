use crate::cmd::*;
use crate::cmd::sts_handlers::StsLDAPLoginKeyReservation;

pub struct StsLDAPLoginReservation {
    pub(crate) source: Option<StsLDAPLoginKeyReservation>,
}

impl StsLDAPLoginReservation {
pub(crate) fn commit(&mut self) {
        // r == nil || r.source == nil
        let source = match self.source.take() {
            None => return,
            Some(reservation) => reservation,
        };
        let mut source = source;
        source.commit_at(utc_now());
    }

pub fn cancel(&mut self) {
        let source = match self.source.take() {
            None => return,
            Some(reservation) => reservation,
        };
        let mut source = source;
        source.cancel_at(utc_now());
    }
}
