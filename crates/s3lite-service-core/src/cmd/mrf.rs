//! PORT OF go-src/cmd/mrf.go (290 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::cmd::PartialOperation;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;

use s3lite_admin_types as admin_types;
use s3lite_kernel::domain::kernel::wildcard;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use std::sync::LazyLock;







impl HealState {
    /// Queue a partial operation for the MRF healer: the test hook, when set, receives it in place of the queue.
    pub fn add_partial_op(&self, op: PartialOperation) {
        if let Some(f) = self.mrf_partial_op_hook.load_full() {
            (*f)(op);
            return;
        }
        self.mrf_state.add_partial_op(op);
    }
}








#[cfg(test)]
#[path = "mrf_tests.rs"]
mod tests;
