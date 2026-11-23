use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicBool, Ordering};

// What each set's listing ended with, shared by the per-set tasks and the merger.
pub struct SetListingErrors {
    pub(super) errors: std::sync::Mutex<Vec<Option<Error>>>,
    pub(super) all_at_eof: AtomicBool,
}

impl SetListingErrors {
pub(super) fn new() -> Self {
        Self { errors: std::sync::Mutex::new(Vec::new()), all_at_eof: AtomicBool::new(true) }
    }

// Makes room for the next set and returns its index.
    pub(super) fn add_set(&self) -> usize {
        let mut errors = self.errors.lock().unwrap();
        errors.push(None);
        errors.len() - 1
    }

pub(super) fn record(&self, index: usize, result: Result<()>) {
        if result.is_ok() {
            self.all_at_eof.store(false, Ordering::SeqCst);
        }
        self.errors.lock().unwrap()[index] = result.err();
    }

// The error that stops the merge at a set's stream, once that stream is exhausted.
    pub(super) fn terminal_error(&self, index: usize) -> Result<()> {
        let mut errors = self.errors.lock().unwrap();
        let Some(err) = &errors[index] else {
            return Ok(());
        };
        // Keep the existing aggregate handling of absent paths and buckets.
        if s3lite_errkit::is_stream_end(err) || is_all_not_found(std::slice::from_ref(&errors[index])) {
            return Ok(());
        }
        Err(s3lite_errkit::share_slot(&mut errors[index]).unwrap())
    }

// A panicked set task has no error of its own; its ended stream must not read as "no more entries".
    pub(super) fn mark_task_failed(&self, index: usize, failure: &dyn std::fmt::Display) {
        self.errors.lock().unwrap()[index] = Some(anyhow!("set listing task failed: {failure}"));
    }

// The result of the merged listing, from the merge and what every set ended with. We should return the per drive errors.
    pub(super) fn conclude(&self, ctx: &Ctx, merged: Result<()>) -> Result<()> {
        let mut errors = self.errors.lock().unwrap();
        if is_all_not_found(&errors) {
            if is_all_volume_not_found(&errors) {
                return Err(anyhow::Error::new(StorageError::VolumeNotFound));
            }
            return Ok(());
        }

        merged?;

        if context_canceled(ctx) {
            return Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)));
        }

        for slot in errors.iter_mut() {
            if slot.as_ref().is_some_and(s3lite_errkit::is_stream_end) {
                continue;
            }
            if slot.as_ref().is_none_or(|err| context_canceled(ctx) || s3lite_ctx::is_canceled(err)) {
                self.all_at_eof.store(false, Ordering::SeqCst);
                continue;
            }
            storage_log_if(ctx, slot.as_ref(), &[]);
            return Err(slot.take().unwrap());
        }
        if self.all_at_eof.load(Ordering::SeqCst) {
            return Err(anyhow::Error::new(s3lite_errkit::StreamEnd));
        }
        Ok(())
    }
}
