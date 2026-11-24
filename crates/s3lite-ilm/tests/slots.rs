//! The slots of the lifecycle services: a slot that holds a service of another type panics when the concrete one is asked for.
use s3lite_ilm::{AppState, ExpiryFigures, ExpiryStateHandle, IlmSlots};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// An expiry state that is not the one of the lifecycle crate.
struct Foreign;

s3lite_service_core::impl_hub_any!(Foreign);

impl ExpiryStateHandle for Foreign {
    fn figures(&self) -> ExpiryFigures {
        ExpiryFigures::default()
    }
    fn set_worker_count(self: Arc<Self>, _worker_count: i32) {}
}

#[test]
fn a_slot_that_holds_another_service_panics_when_the_concrete_one_is_asked_for() {
    let app = AppState::new();
    app.ilm.expiry_state.svc_set(Some(Arc::new(Foreign)));
    let payload = catch_unwind(AssertUnwindSafe(|| app.ilm.expiry_state_now())).err().expect("another type");
    let text = payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(|text| text.to_string())).unwrap_or_default();
    assert!(text.contains("the slot holds another type"), "{text}");
}
