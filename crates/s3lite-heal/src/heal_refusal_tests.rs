use crate::{AppState, ErrorCodeMapExt, HealSequenceRequest, new_heal_sequence, new_heal_state};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_HEAL_ALREADY_RUNNING};
use std::sync::Arc;

#[test]
fn a_duplicate_heal_reports_the_identity_of_the_refused_request() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let state = new_heal_state(Ctx::background(), false);
    let request_at = |client_addr, seconds| {
        let mut sequence = new_heal_sequence(
            app,
            Ctx::background(),
            HealSequenceRequest {
                bucket: "photos",
                obj_prefix: "archive",
                client_addr,
                force_start: false,
                heal_options: Default::default(),
            },
        );
        Arc::get_mut(&mut sequence).unwrap().start_time = Timestamp::from_secs_nanos(seconds, 0);
        sequence
    };
    let running = request_at("192.0.2.10:9100", 1_700_000_000);
    let duplicate = request_at("192.0.2.11:9100", 1_700_000_010);
    assert!(state.register(&running).is_none());

    let (body, error, detail) = state.refusal_if_running(&duplicate).unwrap();

    assert!(body.is_empty());
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_HEAL_ALREADY_RUNNING).code);
    assert!(detail.contains(&duplicate.client_address), "{detail}");
    assert!(detail.contains(&duplicate.start_time.to_http_date()), "{detail}");
    assert!(detail.ends_with(&duplicate.client_token), "{detail}");
    assert!(Arc::ptr_eq(&state.get_heal_sequence("photos/archive").0.unwrap(), &running));
}
