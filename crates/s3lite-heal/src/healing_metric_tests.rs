//! The names of the kinds of healing metrics, the wait for a quiet node, the heal tasks that find no background sequence and the
//! heal services that are installed on their first use.
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::{
    AppState, BackgroundHealProgress, BackgroundHealView, ErrorCodeMapExt, HealDoneCh, HealEntryResult,
    HealOpsError, HealResult, HealSequence, HealSequenceStatus, HealSlots, HealSource,
    MAX_UNCONSUMED_HEAL_RESULT_ITEMS, heal_bucket, healing_metric_string, new_heal_state, perform_heal_object,
    wait_for_low_io,
};
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_HEAL_ALREADY_RUNNING, ERR_HEAL_INVALID_CLIENT_TOKEN, ERR_HEAL_OVERLAPPING_PATHS, ERR_NONE};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;

mod healing_metric_names;
mod healing_metric_results;
use healing_metric_names::{result_item, sequence};
