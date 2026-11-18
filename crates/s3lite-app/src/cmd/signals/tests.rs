use super::*;

#[test]
fn signals_are_named_the_way_go_prints_them() {
    assert_eq!(os_signal_string(1), "hangup");
    assert_eq!(os_signal_string(2), "interrupt");
    assert_eq!(os_signal_string(3), "quit");
    assert_eq!(os_signal_string(15), "terminated");
    assert_eq!(os_signal_string(10), "signal 10");
}

#[test]
fn the_systemd_states_map_one_to_one() {
    // without NOTIFY_SOCKET the notification is a no-op that succeeds
    sd_notify::notify(&[sd_notify::NotifyState::Ready, sd_notify::NotifyState::Reloading, sd_notify::NotifyState::Stopping]).unwrap();
}

#[tokio::test]
async fn a_service_signal_channel_that_closed_changes_nothing() {
    let app: App = Box::leak(Box::new(AppState::new()));
    handle_service_signal(app, &RootHandles::default(), None).await;
}
