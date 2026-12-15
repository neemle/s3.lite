use super::super::{AMQPArgs, new_amqp_target};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, store};
use std::io;
use std::sync::{Arc, Mutex};

#[test]
fn an_unreachable_amqp_broker_is_logged_once_and_its_refusal_is_returned() {
    let diagnostics = Arc::new(Mutex::new(Vec::new()));
    let logged = diagnostics.clone();
    let args = AMQPArgs { url: "amqp://queue.example:5672/archive".into(), ..Default::default() };
    let mut target = new_amqp_target("archive", args, Arc::new(move |_, failure, id, _| {
        logged.lock().unwrap().push((id.to_string(), failure.unwrap().to_string()));
    })).unwrap();
    Arc::get_mut(&mut target).unwrap().dial = Box::new(|_| {
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });

    let failure = target.save(event::Event::default()).unwrap_err();

    assert!(crate::pkg::net::is_conn_refused_err(&failure), "the refusal itself reaches the caller: {failure}");
    assert_eq!(diagnostics.lock().unwrap().len(), 1);
    assert_eq!(diagnostics.lock().unwrap()[0].0, "archive:amqp");
}

#[test]
fn an_amqp_startup_error_that_is_no_refusal_is_returned_and_not_logged() {
    let diagnostics = Arc::new(Mutex::new(Vec::new()));
    let logged = diagnostics.clone();
    let args = AMQPArgs { url: "amqp://queue.example:5672/archive".into(), ..Default::default() };
    let mut target = new_amqp_target("archive", args, Arc::new(move |_, failure, id, _| {
        logged.lock().unwrap().push((id.to_string(), failure.unwrap().to_string()));
    })).unwrap();
    Arc::get_mut(&mut target).unwrap().dial = Box::new(|_| {
        Err(anyhow::anyhow!("broker rejected AMQP credentials"))
    });

    let failure = target.is_active().unwrap_err();

    assert_eq!(failure.to_string(), "broker rejected AMQP credentials");
    assert!(diagnostics.lock().unwrap().is_empty());
}

#[test]
fn a_closed_amqp_target_rejects_direct_notifications_before_dialing() {
    let args = AMQPArgs { url: "amqp://queue.example:5672/archive".into(), ..Default::default() };
    let mut target = new_amqp_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    let attempted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let dialed = attempted.clone();
    Arc::get_mut(&mut target).unwrap().dial = Box::new(move |_| {
        dialed.store(true, std::sync::atomic::Ordering::SeqCst);
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });

    target.close().unwrap();
    let failure = target.save(event::Event::default()).unwrap_err();

    assert_eq!(failure.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(!attempted.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn a_closed_amqp_target_rejects_queued_notifications_without_writing_them() {
    let directory = QueueDirectory::new();
    let args = AMQPArgs {
        url: "amqp://queue.example:5672/archive".into(),
        queue_dir: directory.path().to_string_lossy().into_owned(),
        queue_limit: 4,
        ..Default::default()
    };
    let target = new_amqp_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    target.close().unwrap();

    let result = target.save(event::Event::default());

    assert_eq!(result.unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(target.store().unwrap().length(), 0);
}
