//! PORT OF go-src/cmd/mrf.go (290 lines)
#![warn(unused_must_use)]
use super::*;
use crate::cmd::PartialOperation;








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
