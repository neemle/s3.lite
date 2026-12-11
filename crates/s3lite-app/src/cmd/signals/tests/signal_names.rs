use super::*;

pub(super) fn restarted() -> anyhow::Result<()> {
    Ok(())
}

pub(super) fn process_stop(app: App) -> ProcessStop {
    // Each test shuts down its own state; the global context cannot be reset for the other tests.
    ProcessStop { cancel_background: || {}, ..ProcessStop::new(app, RootHandles::new(restarted)) }
}

/// What a stop did, in order, without touching the process.
#[derive(Default)]
pub(super) struct RecordedStop {
    pub(super) events: Mutex<Vec<&'static str>>,
    pub(super) restart_fails: bool,
}

impl RecordedStop {
    pub(super) fn events(&self) -> Vec<&'static str> {
        self.events.lock().unwrap().clone()
    }
}

impl StopEffects for RecordedStop {
    async fn stop_server(&self) {
        self.events.lock().unwrap().push("stop");
    }

    fn release_outputs(&self) {
        self.events.lock().unwrap().push("release");
    }

    fn restart_process(&self) -> Result<()> {
        self.events.lock().unwrap().push("restart");
        if self.restart_fails { Err(anyhow!("exec failed")) } else { Ok(()) }
    }
}

async fn status_after(app: App, effects: &RecordedStop) -> i32 {
    let _environment = Environment::lock();
    tokio::time::timeout(Duration::from_secs(30), handle_signals(app, effects)).await.expect("the handler ends the run")
}

#[test]
fn signals_are_named_the_way_reference_prints_them() {
    assert_eq!(os_signal_string(1), "hangup");
    assert_eq!(os_signal_string(2), "interrupt");
    assert_eq!(os_signal_string(3), "quit");
    assert_eq!(os_signal_string(15), "terminated");
    assert_eq!(os_signal_string(10), "signal 10");
}

#[test]
fn a_service_signal_ends_the_run_only_when_it_asks_to_stop_or_restart() {
    assert!(matches!(StopReason::of_service_signal(Some(ServiceRestart)), Some(StopReason::ServiceRestart)));
    assert!(matches!(StopReason::of_service_signal(Some(ServiceStop)), Some(StopReason::ServiceStop)));
    assert!(StopReason::of_service_signal(Some(ServiceFreeze)).is_none());
    assert!(StopReason::of_service_signal(None).is_none());
}

#[test]
fn the_exit_status_of_a_clean_stop_is_zero_except_for_a_hangup() {
    assert_eq!(StopReason::OsSignal(Some(15)).clean_status(), 0);
    assert_eq!(StopReason::OsSignal(Some(1)).clean_status(), 129);
    assert_eq!(StopReason::OsSignal(None).clean_status(), 0);
    assert_eq!(StopReason::ServiceStop.clean_status(), 0);
    assert_eq!(StopReason::HttpServerError(None).clean_status(), 0);
}

#[tokio::test]
async fn a_signal_of_the_operating_system_stops_the_server_and_ends_with_zero() {
    let app = fresh_app();
    let effects = RecordedStop::default();
    app.life.os_signal_ch.0.try_send(15).unwrap();
    assert_eq!(status_after(app, &effects).await, 0);
    assert_eq!(effects.events(), vec!["stop", "release"]);
}

#[tokio::test]
async fn a_hangup_ends_with_the_status_of_a_process_killed_by_it() {
    let app = fresh_app();
    let effects = RecordedStop::default();
    app.life.os_signal_ch.0.try_send(1).unwrap();
    assert_eq!(status_after(app, &effects).await, 129);
}

#[tokio::test]
async fn an_error_of_the_http_server_stops_the_server() {
    let app = fresh_app();
    let effects = RecordedStop::default();
    app.life.http_server_error_ch.0.send(anyhow!("listener failed")).unwrap();
    assert_eq!(status_after(app, &effects).await, 0);
    assert_eq!(effects.events(), vec!["stop", "release"]);
}

#[tokio::test]
async fn the_admin_api_can_stop_the_server_and_a_service_signal_that_does_not_end_the_run_is_passed_over() {
    let app = fresh_app();
    let effects = RecordedStop::default();
    // the channel holds one signal: the second is sent while the handler already takes the first
    let sender = async {
        app.life.service_signal_ch.send(ServiceReloadDynamic).await.unwrap();
        app.life.service_signal_ch.send(ServiceStop).await.unwrap();
    };
    let (_, status) = tokio::join!(sender, status_after(app, &effects));
    assert_eq!(status, 0);
    assert_eq!(effects.events(), vec!["stop", "release"]);
}

#[tokio::test]
async fn a_restart_stops_the_server_and_starts_the_process_again() {
    let app = fresh_app();
    let effects = RecordedStop::default();
    app.life.service_signal_ch.send(ServiceRestart).await.unwrap();
    assert_eq!(status_after(app, &effects).await, 0);
    assert_eq!(effects.events(), vec!["stop", "restart", "release"]);
}

#[tokio::test]
async fn a_restart_that_does_not_start_the_process_ends_with_status_one() {
    let app = fresh_app();
    let effects = RecordedStop { restart_fails: true, ..Default::default() };
    app.life.service_signal_ch.send(ServiceRestart).await.unwrap();
    assert_eq!(status_after(app, &effects).await, 1);
    assert_eq!(effects.events(), vec!["stop", "restart", "release"]);
}

#[tokio::test(start_paused = true)]
async fn waiting_for_work_gives_up_after_the_limit() {
    assert!(completes_within(Duration::from_secs(60), async {}).await);
    assert!(!completes_within(Duration::from_secs(60), std::future::pending()).await);
}

#[test]
fn systemd_is_told_about_the_states_through_its_socket() {
    let mut environment = Environment::lock();
    let directory = TempDir::new("notify");
    let socket_path = directory.join("notify.sock");
    let socket = std::os::unix::net::UnixDatagram::bind(&socket_path).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    environment.set("NOTIFY_SOCKET", &socket_path);

    sd_notify::notify(&[sd_notify::NotifyState::Ready, sd_notify::NotifyState::Reloading, sd_notify::NotifyState::Stopping]).unwrap();

    let mut buffer = [0u8; 256];
    let length = socket.recv(&mut buffer).unwrap();
    let message = String::from_utf8_lossy(&buffer[..length]).to_string();
    assert!(message.contains("READY=1") && message.contains("RELOADING=1") && message.contains("STOPPING=1"), "{message}");
    environment.remove("NOTIFY_SOCKET");
    sd_notify::notify(&[sd_notify::NotifyState::Ready]).unwrap();
}
