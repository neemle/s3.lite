use super::super::{AMQPArgs, new_amqp_target};
use crate::internal::{event, store};
use std::io;
use std::sync::{Arc, Mutex};

#[test]
fn an_unreachable_amqp_broker_is_reported_offline_without_a_log() {
    let diagnostics = Arc::new(Mutex::new(Vec::new()));
    let logged = diagnostics.clone();
    let args = AMQPArgs { url: "amqp://queue.example:5672/archive".into(), ..Default::default() };
    let mut target = new_amqp_target("archive", args, Arc::new(move |_, failure, _, _| {
        logged.lock().unwrap().push(failure.unwrap().to_string());
    })).unwrap();
    Arc::get_mut(&mut target).unwrap().dial = Box::new(|_| {
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });

    let failure = target.save(event::Event::default()).unwrap_err();

    assert_eq!(failure.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(diagnostics.lock().unwrap().is_empty());
}

#[test]
fn an_amqp_startup_error_preserves_the_diagnostic_and_target_name() {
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
    assert_eq!(*diagnostics.lock().unwrap(), [("archive:amqp".into(), failure.to_string())]);
}
