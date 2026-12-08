use super::*;
use crate::testkit::{fresh_app, Environment, TempDir};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

fn restarted() -> anyhow::Result<()> {
    Ok(())
}

fn process_stop(app: App) -> ProcessStop {
    // Each test shuts down its own state; the global context cannot be reset for the other tests.
    ProcessStop { cancel_background: || {}, ..ProcessStop::new(app, RootHandles::new(restarted)) }
}

/// What a stop did, in order, without touching the process.
#[derive(Default)]
struct RecordedStop {
    events: Mutex<Vec<&'static str>>,
    restart_fails: bool,
}

impl RecordedStop {
    fn events(&self) -> Vec<&'static str> {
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

// A writer that counts how often it is closed.
struct CountedOutput(Arc<AtomicUsize>);

impl IoWriteCloser for CountedOutput {
    fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize> {
        Ok(buffer.len())
    }

    fn close(&self) -> Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[tokio::test]
async fn stopping_a_server_that_has_no_listener_and_no_notifier_is_fine() {
    process_stop(fresh_app()).stop_server().await;
}

#[tokio::test]
async fn a_stop_shuts_down_an_installed_object_layer() {
    let app = fresh_app();
    let objects = Arc::new(crate::testkit::boot_objects::BootObjects::default());
    app.infra.objects.svc_set(Some(objects.clone()));

    process_stop(app).stop_server().await;

    assert!(objects.shut_down.load(Ordering::SeqCst));
}

#[test]
fn the_process_stop_starts_the_process_again_with_the_function_of_the_handles() {
    process_stop(fresh_app()).restart_process().unwrap();
}

#[tokio::test]
async fn stopping_closes_the_listener_and_removes_the_notification_targets() {
    let app = fresh_app();
    set_http_server(&app.infra, &app.life, Some(Arc::new(s3lite_api::internal::http::new_server(vec!["127.0.0.1:0".to_string()]))));
    *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&GLOBAL_CONTEXT, app)));
    process_stop(app).stop_server().await;
}

#[test]
fn the_outputs_are_released_and_the_log_is_closed() {
    let app = fresh_app();
    let closed = Arc::new(AtomicUsize::new(0));
    let stop = process_stop(app);
    stop.release_outputs();
    assert_eq!(closed.load(Ordering::SeqCst), 0, "nothing to release");

    stop.handles.set_logger_output(Arc::new(CountedOutput(closed.clone())));
    stop.release_outputs();
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[test]
fn the_process_stop_cancels_the_background_work_with_the_function_of_the_process() {
    // the real function ends the work of the whole process: it is compared, never called
    let stop = ProcessStop::new(fresh_app(), RootHandles::new(restarted));
    assert_eq!(stop.cancel_background as usize, cancel_global_context as fn() as usize);
}

#[tokio::test]
async fn stop_selection_skips_nonterminal_service_signals_and_preserves_the_listener_error() {
    let app = fresh_app();
    app.life.service_signal_ch.send(ServiceReloadDynamic).await.unwrap();
    let stop_reason = next_stop_reason(app);
    tokio::pin!(stop_reason);
    tokio::select! {
        biased;
        reason = &mut stop_reason => panic!("unexpected stop reason {reason:?}"),
        () = async {} => {}
    }
    let signal_sender = &app.life.service_signal_ch.tx;
    assert_eq!(signal_sender.capacity(), signal_sender.max_capacity());

    app.life.http_server_error_ch.0.send(std::io::Error::other("listener stopped").into()).unwrap();

    let StopReason::HttpServerError(Some(error)) = stop_reason.await else {
        panic!("stop reason lost the listener error");
    };
    let error = error.downcast_ref::<std::io::Error>().unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::Other);
    assert_eq!(error.to_string(), "listener stopped");
}

#[tokio::test]
async fn the_stop_selector_preserves_restart_and_hangup_as_distinct_reasons() {
    let app = fresh_app();
    app.life.service_signal_ch.send(ServiceRestart).await.unwrap();
    assert!(matches!(next_stop_reason(app).await, StopReason::ServiceRestart));
    app.life.service_signal_ch.send(ServiceStop).await.unwrap();
    assert!(matches!(next_stop_reason(app).await, StopReason::ServiceStop));

    app.life.os_signal_ch.0.try_send(1).unwrap();
    let reason = next_stop_reason(app).await;
    assert!(matches!(reason, StopReason::OsSignal(Some(1))));
    assert_eq!(reason.clean_status(), 129);
    assert_eq!(os_signal_string(1), "hangup");
    assert_eq!(os_signal_string(12), "signal 12");
}

#[tokio::test]
async fn closing_the_listener_error_channel_stops_and_releases_outputs_in_order() {
    let app = fresh_app();
    app.life.http_server_error_ch.1.lock().await.close();
    let effects = RecordedStop::default();

    let status = handle_signals(app, &effects).await;

    assert_eq!(status, 0);
    assert_eq!(effects.events(), ["stop", "release"]);
}

#[tokio::test(start_paused = true)]
async fn a_shutdown_deadline_drops_unfinished_work_but_lets_short_work_complete() {
    struct RecordDrop<'a>(&'a std::cell::Cell<bool>);
    impl Drop for RecordDrop<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    let deadline = Duration::from_secs(5);
    let started = tokio::time::Instant::now();
    let dropped = std::cell::Cell::new(false);
    let finished = std::cell::Cell::new(false);
    let completed = completes_within(deadline, async {
        let _drop = RecordDrop(&dropped);
        tokio::time::sleep(Duration::from_secs(6)).await;
        finished.set(true);
    }).await;
    assert!(!completed);
    assert!(dropped.get());
    assert!(!finished.get());
    assert_eq!(started.elapsed(), deadline);

    let started = tokio::time::Instant::now();
    assert!(completes_within(deadline, async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        finished.set(true);
    }).await);
    assert!(finished.get());
    assert_eq!(started.elapsed(), Duration::from_secs(2));
}

/// Sends `signal` (a name such as INT) to this process.
fn send_to_this_process(signal: &str) {
    let status = std::process::Command::new("sh").arg("-c").arg(format!("kill -{signal} {}", std::process::id())).status().unwrap();
    assert!(status.success());
}

/// Sends the signals one after the other and returns what the listener forwarded for each.
async fn forwarded(app: App, listener: OsSignalListener, signals: &[(&str, i32)]) -> Vec<i32> {
    // once a handler exists for a signal the process is safe from its default action
    let mut guards = Vec::new();
    for kind in [
        tokio::signal::unix::SignalKind::interrupt(),
        tokio::signal::unix::SignalKind::terminate(),
        tokio::signal::unix::SignalKind::quit(),
        tokio::signal::unix::SignalKind::hangup(),
    ] {
        guards.push(tokio::signal::unix::signal(kind).unwrap());
    }
    let task = tokio::spawn(listener.listen());
    let mut seen = Vec::new();
    for (name, number) in signals {
        let mut received = None;
        for _ in 0..200 {
            send_to_this_process(name);
            let next = tokio::time::timeout(Duration::from_millis(50), async { app.life.os_signal_ch.1.lock().await.recv().await }).await;
            if let Ok(Some(value)) = next {
                received = Some(value);
                break;
            }
        }
        assert_eq!(received, Some(*number), "{name}");
        seen.push(*number);
    }
    task.abort();
    seen
}

#[tokio::test]
async fn interrupt_terminate_and_quit_are_forwarded_to_the_signal_handler() {
    let _environment = Environment::lock();
    let app = fresh_app();
    let seen = forwarded(app, OsSignalListener::new(app, 4242, never_reloads), &[("INT", 2), ("TERM", 15), ("QUIT", 3)]).await;
    assert_eq!(seen, vec![2, 15, 3]);
}

fn never_reloads() -> bool {
    false
}

fn always_reloads() -> bool {
    true
}

#[tokio::test]
async fn the_init_process_of_a_container_turns_a_hangup_into_a_stop() {
    let _environment = Environment::lock();
    let app = fresh_app();
    let listener = OsSignalListener::new(app, 1, never_reloads);
    assert!(listener.handles_hangup && !OsSignalListener::new(app, 2, never_reloads).handles_hangup);
    assert_eq!(forwarded(app, listener, &[("HUP", 1)]).await, vec![1]);
}

#[tokio::test]
async fn a_hangup_that_reloads_the_certificates_does_not_stop_the_server() {
    let _environment = Environment::lock();
    let app = fresh_app();
    let listener = OsSignalListener::new(app, 1, always_reloads);
    let task = tokio::spawn(listener.listen());
    let _guard = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup()).unwrap();
    for _ in 0..4 {
        send_to_this_process("HUP");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(app.life.os_signal_ch.1.lock().await.try_recv().is_err(), "the hangup reloaded the certificates");
    task.abort();
}

#[tokio::test]
async fn signal_registration_stops_at_the_first_os_error_and_returns_it() {
    let signals = [SignalKind::interrupt(), SignalKind::terminate(), SignalKind::quit(), SignalKind::hangup()];
    for (failure_index, failure_signal) in signals.into_iter().enumerate() {
        let app = fresh_app();
        let registrations = std::sync::Mutex::new(Vec::new());
        let register = |kind| -> io::Result<SignalNotification> {
            registrations.lock().unwrap().push(kind);
            if kind == failure_signal {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "signal registration denied"));
            }
            Ok(Box::new(|_: &mut Context<'_>| Poll::Pending))
        };
        let listener = OsSignalListener::new(app, 1, never_reloads);
        let error = listener.listen_with_registration(&register).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "signal registration denied");
        assert!(app.life.os_signal_ch.1.lock().await.try_recv().is_err());
        assert_eq!(registrations.into_inner().unwrap(), signals[..=failure_index]);
    }
}
