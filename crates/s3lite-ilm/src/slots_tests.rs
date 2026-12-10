//! The slots of the lifecycle services: a slot that holds a service of another type panics when the concrete one is asked for.
use crate::{
    AppState, ExpiryFigures, ExpiryStateHandle, ExpiryStats, IlmSlots, LastDayTierStats,
    TransitionState, TransitionStateHandle, new_transition_state, validate_transition_tier,
};
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::ilm::{
    LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, LC_EVENT_SRC_S3_COPY_OBJECT,
    LC_EVENT_SRC_S3_PUT_OBJECT, LC_EVENT_SRC_SCANNER,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use tokio::sync::{Mutex, mpsc};

mod slots_queues;
mod slots_metrics;
mod slots_restore_options;
use slots_queues::{single_slot_transition_queue};
