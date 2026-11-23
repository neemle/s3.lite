use s3s::S3Error;
use std::sync::{Mutex, PoisonError};

/// What the precondition callback of the object layer learned: the tags the stored object carries (once it was read
/// far enough) and the error that stopped the read (authorization, decryption, conditional headers).
#[derive(Default)]
pub(super) struct Gate {
    pub(super) tags: Mutex<Option<String>>,
    pub(super) verdict: Mutex<Option<S3Error>>,
}

impl Gate {
pub(super) fn tags(&self) -> Option<String> {
        self.tags.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

pub(super) fn take_verdict(&self) -> Option<S3Error> {
        self.verdict.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

pub(super) fn set(&self, tags: String, verdict: Option<S3Error>) {
        *self.tags.lock().unwrap_or_else(PoisonError::into_inner) = Some(tags);
        *self.verdict.lock().unwrap_or_else(PoisonError::into_inner) = verdict;
    }
}
