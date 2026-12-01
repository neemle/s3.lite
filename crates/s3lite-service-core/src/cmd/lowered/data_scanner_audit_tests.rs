use super::*;
use crate::cmd::AppState;
use parking_lot::Mutex;

#[test]
fn lifecycle_transition_reports_the_transition_event_name_to_the_trace_subscriber() {
    let app = AppState::new();
    let traced = Arc::new(Mutex::new(Vec::new()));
    let capture = traced.clone();
    let tags = HashMap::from([("tier".to_string(), "ARCHIVE".to_string())]);
    let object = ObjectInfo { bucket: "records".into(), name: "report.json".into(), ..Default::default() };
    audit_log_lifecycle(
        app.host_ports(),
        &Ctx::background(),
        object,
        (ILM_TRANSITION, tags.clone()),
        Arc::new(move |event, metadata, error| {
            assert!(error.is_none());
            capture.lock().push((event.to_owned(), metadata.unwrap()));
        }),
    );
    assert_eq!(*traced.lock(), [(String::from("ilm:transition"), tags)]);
}
