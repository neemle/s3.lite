use super::{
    existing_only, log_if_offline, log_unless_offline, not_connected_if_conn_err, not_connected_if_down,
    not_connected_if_refused,
};
use crate::internal::{event, logger, store};
use parking_lot::Mutex;
use std::io::{self, ErrorKind};
use std::sync::Arc;

#[test]
fn a_removed_event_can_be_skipped_but_an_unreadable_queue_reports_an_error() {
    assert_eq!(existing_only::<()>(Err(io::Error::from(ErrorKind::NotFound).into())).unwrap(), None);
    let unreadable = existing_only::<()>(Err(io::Error::from(ErrorKind::PermissionDenied).into())).unwrap_err();
    assert_eq!(unreadable.downcast_ref::<io::Error>().unwrap().kind(), ErrorKind::PermissionDenied);
}

#[test]
fn the_retry_error_preserves_the_difference_between_connection_loss_and_other_failures() {
    for failure in [
        not_connected_if_down(io::Error::from(ErrorKind::HostUnreachable).into()),
        not_connected_if_refused(io::Error::from(ErrorKind::ConnectionRefused).into()),
        not_connected_if_conn_err(anyhow::anyhow!("sql: database is closed")),
    ] {
        assert_eq!(failure.downcast_ref::<store::StoreError>(), Some(&store::StoreError::NotConnected));
    }
    assert_eq!(not_connected_if_down(anyhow::anyhow!("credential expired")).to_string(), "credential expired");
    assert_eq!(not_connected_if_refused(anyhow::anyhow!("authentication failed")).to_string(), "authentication failed");
    assert_eq!(not_connected_if_conn_err(anyhow::anyhow!("table missing")).to_string(), "table missing");
}

#[test]
fn notification_startup_logs_configuration_failures_and_retries_broker_disconnects_quietly() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let recorded = reports.clone();
    let logger: logger::LogOnce = Arc::new(move |_, error, id, _| {
        recorded.lock().push((id.to_owned(), error.unwrap().to_string()));
    });
    let id = event::TargetID { id: "archive".into(), name: "amqp".into() };
    for error in [io::Error::from(ErrorKind::ConnectionRefused), io::Error::from(ErrorKind::ConnectionReset)] {
        log_unless_offline(&logger, &id, &error.into());
    }
    log_unless_offline(&logger, &id, &anyhow::anyhow!("invalid credential file"));

    assert_eq!(*reports.lock(), [("archive:amqp".into(), "invalid credential file".into())]);
}

#[test]
fn a_start_logs_a_refusal_or_a_reset_and_nothing_else() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let recorded = reports.clone();
    let logger: logger::LogOnce = Arc::new(move |_, error, id, _| {
        recorded.lock().push((id.to_owned(), error.unwrap().to_string()));
    });
    let id = event::TargetID { id: "archive".into(), name: "amqp".into() };
    log_if_offline(&logger, &id, &io::Error::from(ErrorKind::ConnectionRefused).into());
    log_if_offline(&logger, &id, &io::Error::from(ErrorKind::ConnectionReset).into());
    log_if_offline(&logger, &id, &anyhow::anyhow!("invalid credential file"));

    assert_eq!(reports.lock().len(), 2);
    assert!(reports.lock().iter().all(|(target, _)| target == "archive:amqp"));
}
