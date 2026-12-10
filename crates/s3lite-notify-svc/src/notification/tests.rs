//! The forwarding of a peer stream: it carries the items, and it ends with the stream or with the context, whichever comes first.
use super::NotificationSys;
use super::peer_notification::forward_channel;
use crate::{
    AppState, BucketMetadata, EventArgs, MetricV2, NotificationRules, NotificationTargets, new_event_notifier,
};
use s3lite_ctx::Ctx;
use s3lite_ilm::{IlmSlots, new_transition_state};
use s3lite_service_core::internal::{event, store};
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc;

fn standalone_notification_system() -> NotificationSys {
    let app = Box::leak(Box::new(AppState::new()));
    NotificationSys::new(Vec::new(), vec![None], app)
}

struct LocalTarget {
    id: event::TargetID,
    closes: AtomicUsize,
}

impl event::Target for LocalTarget {
    fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    fn is_active(&self) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn save(&self, _: event::Event) -> anyhow::Result<()> {
        panic!("delivering an event is outside the target removal path")
    }

    fn send_from_store(&self, _: store::Key) -> anyhow::Result<()> {
        panic!("replaying an event is outside the target removal path")
    }

    fn close(&self) -> anyhow::Result<()> {
        self.closes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        None
    }
}

#[path = "tests/peer_stream_tests.rs"]
mod peer_stream_tests;
#[path = "tests/standalone_local_tests.rs"]
mod standalone_local_tests;
