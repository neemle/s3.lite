//! PORT OF go-src/cmd/mrf.go (290 lines)
#![warn(unused_must_use)]
use crate::heal_ports::HealSlots;
use s3lite_service_core::cmd::cfg;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::cmd::PartialOperation;








/// The queue of partial writes of a process state.
pub trait MrfQueue {
    /// Queue a partial operation for the MRF healer: the test hook, when set, receives it in place of the queue.
    fn add_partial_op(&self, op: PartialOperation);
}

impl MrfQueue for HealState {
    fn add_partial_op(&self, op: PartialOperation) {
        if let Some(f) = self.mrf_partial_op_hook.load_full() {
            (*f)(op);
            return;
        }
        self.mrf_state().add_partial_op(op);
    }
}








#[cfg(test)]
#[path = "mrf_tests.rs"]
mod tests;
