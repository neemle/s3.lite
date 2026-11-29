use crate::cmd::server_main::initialize_server::supervise;
use crate::cmd::BootError;
use anyhow::anyhow;
use crate::testkit::{Environment, RecordedExits, TempDir, fresh_app};
use std::pin::pin;
use std::time::Duration;

#[tokio::test]
async fn a_stop_that_comes_during_the_boot_ends_the_command_with_the_status_of_the_stop() {
    let stopped = tokio::spawn(async { 7 });
    assert_eq!(supervise(pin!(std::future::pending()), stopped).await, 7);
}

#[tokio::test]
async fn a_boot_that_went_through_waits_for_the_stop() {
    let stopped = tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        3
    });
    assert_eq!(supervise(pin!(async { Ok(()) }), stopped).await, 3);
}

#[tokio::test]
async fn a_boot_that_fails_is_reported_and_ends_the_command_with_status_one() {
    let environment = Environment::lock();
    let exits = RecordedExits::install(&environment);
    let never_stopped = tokio::spawn(std::future::pending::<i32>());
    let boot = pin!(async { Err(BootError::fatal("Unable to start the server", anyhow!("no drives"))) });
    let status = supervise(boot, never_stopped).await;
    assert_eq!(status, 1);
    assert_eq!(exits.codes(), vec![1]);
}

#[tokio::test]
async fn a_cancelled_shutdown_task_gives_the_server_command_a_failure_status() {
    let stopped = tokio::spawn(std::future::pending::<i32>());
    stopped.abort();
    assert_eq!(supervise(pin!(std::future::pending()), stopped).await, 1);
}

#[test]
fn relative_configuration_and_log_paths_require_a_working_directory() {
    const CHILD: &str = "S3LITE_APP_UNIT_TEST_REMOVED_CWD";
    if std::env::var_os(CHILD).is_some() {
        let directory = std::env::current_dir().unwrap();
        std::fs::remove_dir(directory).unwrap();
        let dir_error = crate::cmd::new_config_dir("config").err().unwrap();
        assert_eq!(dir_error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
        let options = crate::cmd::StartArgs { log_dir: "logs".into(), ..Default::default() };
        let log_error = crate::cmd::initialize_log_rotate(&options).err().unwrap();
        assert_eq!(log_error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
        return;
    }

    let directory = TempDir::new("removed-working-directory");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cmd::server_main::server_main_tests::relative_configuration_and_log_paths_require_a_working_directory", "--nocapture"])
        .current_dir(directory.path())
        .env(CHILD, "1")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn startup_reports_when_no_file_descriptor_is_available_for_the_api_port() {
    use std::process::Command;

    const CHILD: &str = "S3LITE_APP_UNIT_TEST_FD_LIMIT";
    if std::env::var_os(CHILD).is_some() {
        let mut descriptors = Vec::new();
        loop {
            match std::fs::File::open("/dev/null") {
                Ok(file) => descriptors.push(file),
                Err(error) => {
                    assert_eq!(error.raw_os_error(), Some(24), "{error}");
                    break;
                }
            }
        }
        let context = crate::cmd::ServerCtxt { addr: "127.0.0.1:0".into(), ..Default::default() };
        let error = crate::cmd::server_handle_cmd_args(fresh_app(), context).unwrap_err();
        assert!(error.to_string().contains("Unable to get free port for S3 API"), "{error:#}");
        return;
    }

    let output = Command::new("sh")
        .args(["-c", "ulimit -n 64; exec \"$@\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "cmd::server_main::server_main_tests::startup_reports_when_no_file_descriptor_is_available_for_the_api_port", "--nocapture"])
        .env(CHILD, "1")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn an_invalid_erasure_set_size_rejects_both_command_line_and_config_file_layouts() {
    const CHILD: &str = "S3LITE_APP_UNIT_TEST_ERASURE_SIZE";
    if std::env::var_os(CHILD).is_some() {
        let directory = TempDir::new("invalid-erasure-count");
        let starts = crate::cmd::StartArgs { dirs: vec![directory.join("drive")], ..Default::default() };
        let mut context = crate::cmd::ServerCtxt::default();
        let error = crate::cmd::build_server_ctxt(&starts, &mut context).unwrap_err();
        assert!(error.to_string().contains("Unable to read the erasure set drive count"), "{error:#}");

        let filename = directory.join("config.yaml");
        std::fs::write(&filename, format!("version: v1\npools:\n  - ['{}']\n", directory.join("drive"))).unwrap();
        let error = crate::cmd::merge_server_ctxt_from_config_file(&filename, &mut context).unwrap_err();
        assert!(error.to_string().contains("not-a-count"), "{error:#}");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cmd::server_main::server_main_tests::an_invalid_erasure_set_size_rejects_both_command_line_and_config_file_layouts", "--nocapture"])
        .env(CHILD, "1")
        .env("S3LITE_ERASURE_SET_DRIVE_COUNT", "not-a-count")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn startup_reports_a_default_configuration_directory_under_a_regular_file() {
    use s3lite_api::cmd::{AppState, HostCells};
    use s3lite_api::cmd::ConfigDir;
    use std::sync::{Arc, LazyLock, OnceLock};

    static CONFIG_PATH: OnceLock<String> = OnceLock::new();
    let directory = TempDir::new("default-config-dir");
    std::fs::write(directory.join("occupied"), "configuration backup").unwrap();
    CONFIG_PATH.set(directory.join("occupied/.s3lite")).unwrap();
    let mut cells = HostCells::new();
    cells.rt.default_config_dir = LazyLock::new(|| Arc::new(ConfigDir { path: CONFIG_PATH.get().unwrap().clone() }));
    let app = Box::leak(Box::new(AppState::on(Box::leak(Box::new(cells)))));
    let context = crate::cmd::ServerCtxt { addr: "127.0.0.1:9000".into(), ..Default::default() };

    let error = crate::cmd::server_handle_cmd_args(app, context).unwrap_err();
    assert!(error.to_string().contains("Unable to initialize the config directory"), "{error:#}");
    assert!(error.to_string().contains(&directory.join("occupied")), "{error:#}");
}

#[test]
fn the_proxy_logger_ignores_cancellation_and_accepts_transport_errors() {
    use s3lite_api::internal::logger;
    use std::sync::Arc;

    struct RemoveTarget(Arc<dyn logger::Target>);

    impl Drop for RemoveTarget {
        fn drop(&mut self) {
            logger::SYSTEM_TARGETS.mu.write().retain(|entry| !Arc::ptr_eq(entry, &self.0));
        }
    }

    let _environment = Environment::lock();
    let app = fresh_app();
    let ctx = s3lite_ctx::Ctx::background().child();
    let console = s3lite_api::cmd::new_console_logger(&ctx, Box::new(std::io::sink()));
    let target = RemoveTarget(console.clone());
    assert!(logger::SYSTEM_TARGETS.add_if_absent(target.0.clone()));
    super::server_config::setup_transports(app, &crate::cmd::ServerCtxt::default());
    let forwarder = app.infra.forwarder.read().clone().unwrap();
    assert!(forwarder.pass_host);
    let report = forwarder.logger.as_ref().unwrap();
    let proxy_entries = || console.content().into_iter().filter(|entry| {
        entry.api.as_ref().is_some_and(|api| api.name == "SYSTEM.proxy")
    }).count();

    ctx.cancel();
    report(&ctx.cause_err().unwrap().context("request stopped"));
    assert_eq!(proxy_entries(), 0);
    report(&std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into());
    assert_eq!(proxy_entries(), 1);
}

#[test]
fn the_server_command_installs_its_shutdown_task_during_boot() {
    use std::sync::atomic::{AtomicBool, Ordering};

    const CHILD: &str = "S3LITE_APP_UNIT_TEST_SHUTDOWN_DURING_BOOT";
    if std::env::var_os(CHILD).is_some() {
        static RESTART_ATTEMPTED: AtomicBool = AtomicBool::new(false);
        fn restart() -> anyhow::Result<()> {
            RESTART_ATTEMPTED.store(true, Ordering::SeqCst);
            Err(anyhow!("could not restart process"))
        }

        let environment = Environment::lock();
        let _exits = RecordedExits::install(&environment);
        let app = fresh_app();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let request_restart = tokio::spawn(async move {
                // The shutdown task holds the receiver lock while waiting for a stop signal.
                while app.life.os_signal_ch.1.try_lock().is_ok() {
                    tokio::task::yield_now().await;
                }
                app.life.service_signal_ch.send(s3lite_api::cmd::ServiceSignal::ServiceRestart).await.unwrap();
            });
            let options = crate::cmd::StartArgs::default();
            let handles = crate::cmd::RootHandles::new(restart);
            let status = crate::cmd::server_main(app, &handles, &options).await;
            assert_eq!(status, 1);
            tokio::time::timeout(Duration::from_secs(2), async {
                request_restart.await.unwrap();
                while !RESTART_ATTEMPTED.load(Ordering::SeqCst) {
                    tokio::task::yield_now().await;
                }
            }).await.unwrap();
            assert!(app.infra.object_layer().is_none());
        });
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cmd::server_main::server_main_tests::the_server_command_installs_its_shutdown_task_during_boot", "--nocapture"])
        .env(CHILD, "1")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
}
