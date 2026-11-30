use super::*;
use crate::cmd::rpc_host_of;
use s3lite_dsync::NetLocker;
use s3lite_urlkit as url;

#[test]
fn a_local_endpoint_uses_the_shared_lock_server_or_a_private_fallback() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.srv_host.write() = "storage-west.example.test".into();
    *app.cells.rt.srv_port.write() = "9000".into();
    let rpc = rpc_host_of(app);
    let shared = Svc::new();
    let local = Endpoint {
        is_local: true,
        ..Default::default()
    };

    let fallback = new_lock_api(app, local.clone(), rpc.as_ref(), &shared);
    assert!(fallback.is_local() && fallback.is_online());
    assert_eq!(fallback.string(), "http://storage-west.example.test:9000");

    let shared_locker = Arc::new(new_local_locker(app));
    shared.svc_set(Some(shared_locker.clone()));
    let taken = new_lock_api(app, local, rpc.as_ref(), &shared);
    let expected: Arc<dyn NetLocker> = shared_locker;
    assert!(Arc::ptr_eq(&taken, &expected));
}

#[test]
fn a_remote_endpoint_without_a_lock_connection_is_offline() {
    let app = Box::leak(Box::new(AppState::new()));
    let rpc = rpc_host_of(app);
    let remote = Endpoint {
        url: url::URL {
            scheme: "http".into(),
            host: "storage-east.example.test:9000".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let client = new_lock_api(app, remote, rpc.as_ref(), &Svc::new());
    assert!(!client.is_local() && !client.is_online());
}
