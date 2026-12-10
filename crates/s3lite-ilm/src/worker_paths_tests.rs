use crate::cmd::{
    ExpiryOp, ExpiryState, ExpiryStateHandle, FreeVersionTask, Jentry, TransitionState, apply_expiry_rule,
    gen_transition_obj_name, init_background_expiry,
    new_expiry_state, new_transition_state,
};
use crate::expiry_paths_tests::{KEY, REVISION, app, object, tiered};
use crate::ilm_objects_tests::IlmObjects;
use crate::ilm_ports::IlmSlots;
use crate::ownership_pools_tests::OwnershipPools;
use s3lite_bucket_rules::internal::bucket::{lifecycle, versioning};
use s3lite_ctx::Ctx;
use s3lite_config::internal::config::ilm::Config;
use s3lite_types::cmd::{ObjectInfo, ObjectNotFound, VersionNotFound};
use s3lite_types::reloc::ilm::{LC_EVENT_SRC_S3_PUT_OBJECT, LC_EVENT_SRC_SCANNER};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc};

mod worker_expiry;
mod worker_transition;
use worker_expiry::{stopped_workers, transition_event};
