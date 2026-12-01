use super::*;
use tokio_util::sync::CancellationToken;

#[test]
fn two_service_freezes_hold_requests_until_both_callers_release_their_gate() {
    let life = LifeState::new();
    life.freeze_services();
    let gate = life
        .service_freeze
        .read()
        .clone()
        .unwrap()
        .downcast::<CancellationToken>()
        .unwrap();
    life.freeze_services();
    let shared = life
        .service_freeze
        .read()
        .clone()
        .unwrap()
        .downcast::<CancellationToken>()
        .unwrap();
    assert!(Arc::ptr_eq(&gate, &shared));
    assert_eq!(life.service_freeze_cnt.load(Ordering::SeqCst), 2);

    life.unfreeze_services();
    assert!(!gate.is_cancelled());
    life.unfreeze_services();
    assert!(gate.is_cancelled());
    assert!(life.service_freeze.read().is_none());

    life.unfreeze_services();
    life.freeze_services();
    let restarted = life
        .service_freeze
        .read()
        .clone()
        .unwrap()
        .downcast::<CancellationToken>()
        .unwrap();
    assert!(!restarted.is_cancelled());
    assert_eq!(life.service_freeze_cnt.load(Ordering::SeqCst), 1);
    life.unfreeze_services();
}

#[tokio::test]
async fn lifecycle_signal_delivery_preserves_order_and_reports_a_closed_loop() {
    let life = LifeState::new();
    let channel = &*life.service_signal_ch;
    channel.send(ServiceReloadDynamic).await.unwrap();
    assert_eq!(channel.recv().await, Some(ServiceReloadDynamic));
    channel.send(ServiceStop).await.unwrap();
    assert_eq!(channel.recv().await, Some(ServiceStop));

    channel.rx.lock().await.close();
    assert_eq!(channel.send(ServiceRestart).await.unwrap_err().0, ServiceRestart);
    assert_eq!(channel.recv().await, None);
}

#[tokio::test]
async fn listener_failures_and_os_signals_reach_the_lifecycle_supervisor() {
    let life = LifeState::new();
    let (errors, received_errors) = &*life.http_server_error_ch;
    let (signals, received_signals) = &*life.os_signal_ch;

    errors.send(anyhow::anyhow!("listener stopped")).unwrap();
    assert_eq!(received_errors.lock().await.try_recv().unwrap().to_string(), "listener stopped");
    signals.send(15).await.unwrap();
    assert_eq!(received_signals.lock().await.try_recv().unwrap(), 15);
}

#[test]
fn boot_time_is_captured_once_per_node() {
    let life = LifeState::new();
    let before = std::time::SystemTime::now();
    let boot = *life.boot_time;
    assert!((before..=std::time::SystemTime::now()).contains(&boot));
    assert_eq!(*life.boot_time, boot);
}
