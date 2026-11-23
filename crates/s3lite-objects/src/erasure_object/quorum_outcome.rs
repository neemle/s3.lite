use crate::prelude::*;
use crate::erasure_object::info_version::holds_inline_data;
use crate::erasure_object::object_quorum::ObjectQuorum;

// How the wait for read quorum ended.
#[derive(Default)]
pub(super) struct QuorumOutcome {
    pub(super) quorum: ObjectQuorum,
    pub(super) error: Option<Error>,
    pub(super) total_resp: usize,
}

impl QuorumOutcome {
pub(super) fn adopt(&mut self, evaluation: Result<ObjectQuorum>) {
        match evaluation {
            Ok(quorum) => {
                self.quorum = quorum;
                self.error = None;
            }
            Err(error) => {
                self.quorum = ObjectQuorum::default();
                self.error = Some(error);
            }
        }
    }

// Inlined data is already complete, no need to wait for more disks.
    pub(super) fn is_complete(&self) -> bool {
        self.error.is_none() && holds_inline_data(&self.quorum.file_info)
    }
}
