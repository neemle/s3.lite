use super::*;
use crate::internal::http::new_server;
use std::io::{self, ErrorKind};
use std::sync::Mutex;
use std::time::Duration;

#[tokio::test]
async fn the_tcp_factory_binds_the_requested_loopback_interface() {
    let ctx = Ctx::background().child();
    let addresses = ["127.0.0.1:0".into()];

    let (listener, errors) = TcpListenerFactory.listen(&ctx, &addresses, TCPOptions::default()).await;
    let listener = listener.unwrap();
    let address = listener.addr();
    assert!(address.ip().is_loopback());
    assert_ne!(address.port(), 0);
    assert_eq!(errors.len(), addresses.len());
    assert!(errors[0].is_none());
    listener.close();
    assert!(listener.ctx_done_ch.is_cancelled());
}

struct RefusedAddresses;

#[async_trait::async_trait]
impl ListenerFactory for RefusedAddresses {
    async fn listen(
        &self,
        ctx: &Ctx,
        addresses: &[String],
        options: TCPOptions,
    ) -> (Option<Arc<HttpListener>>, Vec<Option<Error>>) {
        assert!(!ctx.is_cancelled());
        assert_eq!(addresses, ["127.0.0.1:9000", "127.0.0.1:9001"]);
        assert_eq!(options.idle_timeout, Duration::from_secs(5));
        let errors = vec![
            Some(io::Error::from(ErrorKind::AddrInUse).into()),
            Some(io::Error::from(ErrorKind::PermissionDenied).into()),
        ];
        (None, errors)
    }
}

#[tokio::test]
async fn initialization_reports_each_address_and_error_from_the_factory() {
    let mut server = new_server(vec!["127.0.0.1:9000".into(), "127.0.0.1:9001".into()]);
    server.tcp_options.idle_timeout = Duration::from_secs(5);
    let ctx = Ctx::background();
    let failures = Mutex::new(Vec::new());
    let initialized = server
        .initialize_with_listener(
            &ctx,
            |address, error| {
                let kind = error.downcast_ref::<io::Error>().unwrap().kind();
                failures.lock().unwrap().push((address.to_owned(), kind));
            },
            &RefusedAddresses,
        )
        .await;

    assert_eq!(initialized.err().unwrap().to_string(), "no available interface found");
    assert!(server.listener.lock().is_none());
    assert_eq!(
        failures.into_inner().unwrap(),
        [
            ("127.0.0.1:9000".to_owned(), ErrorKind::AddrInUse),
            ("127.0.0.1:9001".to_owned(), ErrorKind::PermissionDenied),
        ],
    );
}
