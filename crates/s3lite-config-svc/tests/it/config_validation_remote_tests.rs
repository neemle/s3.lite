//! Validation of sub-systems that reach a remote service, against local sockets.
use s3lite_config_svc::cmd::AppState;
use s3lite_config_svc::internal::config;
use s3lite_ctx::Ctx;
use std::io::{Read, Write};
use std::net::TcpListener;

fn state_with_registered_keys() -> AppState {
    let state = AppState::new();
    let _help = crate::HELP_LOCK.lock().unwrap();
    s3lite_config_svc::init_help(state.host_ports());
    state
}

fn settings(sub_sys: &str, key: &str, value: &str) -> config::Config {
    let mut settings = config::Config::default();
    let target = settings.entry(sub_sys.into()).or_default().entry(config::DEFAULT.into()).or_default();
    target.set(key, value);
    settings
}

#[tokio::test]
async fn an_etcd_that_does_not_answer_fails_the_validation() {
    let state = state_with_registered_keys();
    let ctx = Ctx::background();
    // the port of a listener that is closed again: nothing accepts there
    let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let unreachable = settings(config::ETCD_SUB_SYS, "endpoints", &format!("http://{address}"));

    let outcome = s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &unreachable, config::ETCD_SUB_SYS, None).await;
    assert!(outcome.is_err(), "connecting is the validation");
}

#[tokio::test]
async fn a_policy_plugin_that_answers_is_accepted() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/policy", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let read = stream.read(&mut request).unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap();
        String::from_utf8_lossy(&request[..read]).into_owned()
    });
    let state = state_with_registered_keys();
    let ctx = Ctx::background();
    let plugin = settings(config::POLICY_PLUGIN_SUB_SYS, "url", &url);

    s3lite_config_svc::validate_sub_sys_config(&state, &ctx, &plugin, config::POLICY_PLUGIN_SUB_SYS, None).await.unwrap();
    assert!(server.join().unwrap().contains("/policy"), "the configured endpoint was asked");
}
