use crate::prelude::*;
use crate::*;
use crate::replica_content::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use crate::replica_content::tests::same_that::counted;

/// A content source: how often it was opened and how often a reader it gave was closed.
#[derive(Clone, Default)]
pub(super) struct Counters {
    pub(super) opened: Arc<AtomicUsize>,
    pub(super) closed: Arc<AtomicUsize>,
}

impl Counters {
pub(super) fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

pub(super) fn closed(&self) -> usize {
        self.closed.load(Ordering::SeqCst)
    }

/// An opener of a reader over the bytes.
    pub(super) fn serving(&self, bytes: Vec<u8>) -> ReplicaContentOpenFn {
        let counters = self.clone();
        Arc::new(move || {
            counters.opened.fetch_add(1, Ordering::SeqCst);
            let reader = counted(Box::new(std::io::Cursor::new(bytes.clone())), counters.closed.clone());
            Box::pin(async move { Ok(reader) })
        })
    }

/// An opener that fails.
    pub(super) fn failing(&self, message: &'static str) -> ReplicaContentOpenFn {
        let counters = self.clone();
        Arc::new(move || {
            counters.opened.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Err(anyhow!(message)) })
        })
    }
}
