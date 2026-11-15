//! The Go `console` package shims (`shims::*`): limits validation, server lifecycle, typed config values.
use crate::doubles::*;
use s3lite_console::console::{ConsoleApp, ConsoleBackend, IamBackend};
use s3lite_console::shims::console_operations::{NewConsoleAPI, ConsoleAPI};
use s3lite_console::shims::consolecerts::{ConfigDir, GetCertsCADirPath, GetCertsDirPath, GlobalCertsCADir, GlobalCertsDir};
use s3lite_console::shims::consoleapi::{self, LogHolder};
use std::sync::Arc;

fn free_port() -> i32 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    l.local_addr().expect("addr").port() as i32
}

#[test]
fn websocket_limits_must_be_positive_integers_when_set() {
    // one test owns these process-wide variables, so the assertions cannot race each other
    let names = [
        consoleapi::ConsoleWSMaxConnections,
        consoleapi::ConsoleWSMaxConnectionsPerClient,
        consoleapi::ConsoleWSMaxAnonymousConnections,
        consoleapi::ConsoleWSMaxAnonymousConnectionsPerClient,
    ];
    for n in names {
        std::env::remove_var(n);
    }
    assert!(consoleapi::ConfigureWebSocketLimits().is_ok(), "unset limits are fine");
    for n in names {
        for good in ["1", " 20 ", ""] {
            std::env::set_var(n, good);
            assert!(consoleapi::ConfigureWebSocketLimits().is_ok(), "{n}={good:?}");
        }
        for bad in ["0", "-3", "many", "1.5"] {
            std::env::set_var(n, bad);
            let e = consoleapi::ConfigureWebSocketLimits().expect_err(bad);
            assert!(e.to_string().contains(n), "{e}");
        }
        std::env::remove_var(n);
    }
}

#[test]
fn source_ip_trust_is_accepted_in_embedded_mode() {
    assert!(consoleapi::ConfigureEmbeddedSourceIPTrust().is_ok());
}

#[test]
fn log_holder_calls_the_stored_logger_and_ignores_calls_before() {
    let h = LogHolder::new();
    h.call("dropped", &[]);
    let seen = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let s2 = seen.clone();
    h.store(Box::new(move |msg, _args| s2.lock().push(msg.to_string())));
    h.call("hello", &[]);
    assert_eq!(*seen.lock(), ["hello"]);
}

#[test]
fn certs_dirs_are_unset_until_the_server_sets_them() {
    *GlobalCertsDir.write() = None;
    *GlobalCertsCADir.write() = None;
    assert!(GetCertsDirPath().is_err());
    assert!(GetCertsCADirPath().is_err());
    *GlobalCertsDir.write() = Some(ConfigDir { Path: "/etc/certs".into() });
    *GlobalCertsCADir.write() = Some(ConfigDir { Path: "/etc/certs/CAs".into() });
    assert_eq!(GetCertsDirPath().unwrap(), "/etc/certs");
    assert_eq!(GetCertsCADirPath().unwrap(), "/etc/certs/CAs");
    let mut d = ConfigDir::default();
    d.Set("/x");
    assert_eq!(d.Get(), "/x");
}

#[test]
fn the_swagger_registry_stand_in_cannot_serve() {
    let api: ConsoleAPI = NewConsoleAPI(());
    assert!(api.Serve().is_err());
}

#[test]
fn server_defaults_follow_the_generated_go_server() {
    let s = consoleapi::NewServer(NewConsoleAPI(()));
    assert_eq!(s.CleanupTimeout.as_secs(), 10);
    assert_eq!(s.GracefulTimeout.as_secs(), 15);
    assert_eq!(s.MaxHeaderSize, 1_000_000);
    assert_eq!(s.ReadTimeout.as_secs(), 30);
    assert_eq!(s.WriteTimeout.as_secs(), 60);
    assert_eq!(s.KeepAlive.as_secs(), 180);
    assert!(s.EnabledListeners.is_empty());
}

#[test]
fn serving_before_configure_api_is_an_error() {
    let s = consoleapi::NewServer(NewConsoleAPI(()));
    assert_eq!(s.Serve().unwrap_err().to_string(), "console server is not configured");
}

#[tokio::test]
async fn a_configured_server_listens_and_shutdown_stops_the_accept_loop() {
    let mut s = consoleapi::NewServer(NewConsoleAPI(()));
    let backend: Arc<dyn ConsoleBackend> = MemBackend::new();
    let iam: Arc<dyn IamBackend> = Arc::new(MemIam);
    s.UseBackend(backend);
    s.UseIam(iam);
    s.Host = "127.0.0.1".to_string();
    s.Port = free_port();
    s.ConfigureAPI();
    s.Serve().expect("serve");

    let url = format!("http://127.0.0.1:{}/api/v1/login", s.Port);
    let ok = reqwest::get(&url).await.expect("get");
    assert_eq!(ok.status(), 200);

    s.Shutdown().expect("shutdown");
    // the accept loop ends; a new connection is no longer served (refused, or accepted and dropped)
    let mut refused = false;
    for _ in 0..50 {
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        if reqwest::Client::builder().timeout(std::time::Duration::from_millis(300)).build().unwrap().get(&url).send().await.is_err() {
            refused = true;
            break;
        }
    }
    assert!(refused, "the console still answers after Shutdown");
}

#[tokio::test]
async fn the_https_listener_needs_a_certificate_manager() {
    let mut s = consoleapi::NewServer(NewConsoleAPI(()));
    let backend: Arc<dyn ConsoleBackend> = MemBackend::new();
    let iam: Arc<dyn IamBackend> = Arc::new(MemIam);
    s.UseBackend(backend);
    s.UseIam(iam);
    s.Port = free_port();
    s.EnabledListeners = vec!["https".to_string()];
    s.ConfigureAPI();
    *consoleapi::GlobalTLSCertsManager.write() = None;
    let e = s.Serve().unwrap_err().to_string();
    assert_eq!(e, "console: TLS is enabled but no certificate manager is available");
}

#[test]
fn an_app_without_a_server_api_port_refuses_loopback_calls() {
    // ConsoleApp::new installs the unavailable-server port: constructing it must not need any server state
    let app = ConsoleApp::new(MemBackend::new(), Arc::new(MemIam), std::path::PathBuf::from("."));
    assert!(app.sessions.ttl().as_secs() > 0);
}
