use s3lite_api::prelude::*;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::{color, logger};

/// The warnings collected during boot, printed at the end of the startup so they are more noticeable. Clones share the list.
#[derive(Clone, Default)]
pub(crate) struct BootWarnings(pub(super) Arc<PLMutex<Vec<String>>>);

impl BootWarnings {
pub(crate) fn push(&self, warning: &str) {
        self.0.lock().push(color::yellow_bold(warning));
    }

pub(crate) fn print(&self) {
        for warning in self.0.lock().iter() {
            logger::warning(warning, &[]);
        }
    }

#[cfg(test)]
    pub(crate) fn texts(&self) -> Vec<String> {
        self.0.lock().clone()
    }
}
