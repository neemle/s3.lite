use crate::cmd::boot::config_init::{serve_http, serve_http_with_listener};
use crate::cmd::boot::boot_init::build_with_listener;
use crate::cmd::{RootHandles, new_http_server_of};
use crate::testkit::{Environment, TempDir};
use crate::testkit::fresh_app;
use anyhow::Error;
use s3lite_ctx::Ctx;
use s3lite_http::internal::http as xhttp;
use s3lite_http::internal::http::ListenerFactory;
use std::future::Future;
use std::io::{self, ErrorKind};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

type ListenResult = (Option<Arc<xhttp::HttpListener>>, Vec<Option<Error>>);
type ListenFuture<'a> = Pin<Box<dyn Future<Output = ListenResult> + Send + 'a>>;

enum ListenerFailure {
    Bind,
    Accept,
    AllAddresses,
}

impl ListenerFactory for ListenerFailure {
    fn listen<'factory, 'context, 'addresses, 'future>(
        &'factory self,
        ctx: &'context Ctx,
        addresses: &'addresses [String],
        options: xhttp::TCPOptions,
    ) -> ListenFuture<'future>
    where
        'factory: 'future,
        'context: 'future,
        'addresses: 'future,
        Self: 'future,
    {
        Box::pin(async move {
            match self {
                Self::Bind => {
                    assert_eq!(addresses, ["127.0.0.1:9000"]);
                    let error = io::Error::from(ErrorKind::AddrInUse).into();
                    (None, vec![Some(error)])
                }
                Self::Accept => {
                    let (listener, errors) = xhttp::TcpListenerFactory.listen(ctx, addresses, options).await;
                    listener.as_ref().unwrap().close();
                    (listener, errors)
                }
                Self::AllAddresses => {
                    if let Some(trace) = options.trace.as_ref() {
                        trace("binding the configured listener");
                    }
                    (None, addresses.iter().map(|_| Some(io::Error::from(ErrorKind::AddrInUse).into())).collect())
                }
            }
        })
    }
}

#[tokio::test]
async fn app_startup_signals_when_the_factory_cannot_bind_a_listener() {
    let app = fresh_app();
    let server = xhttp::new_server(vec!["127.0.0.1:9000".into()]);

    serve_http_with_listener(app, &server, &ListenerFailure::Bind).await;

    let error = app.life.http_server_error_ch.1.lock().await.try_recv().unwrap();
    assert_eq!(error.to_string(), "no available interface found");
    assert!(server.listener.lock().is_none());
}

#[tokio::test]
async fn app_startup_forwards_an_accept_failure_after_a_listener_was_bound() {
    let app = fresh_app();
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".into()]);
    server.use_fallback(xhttp::not_found_fallback());

    tokio::time::timeout(
        Duration::from_secs(2),
        serve_http_with_listener(app, &server, &ListenerFailure::Accept),
    )
    .await
    .expect("the closed listener should end the accept loop");

    let error = app.life.http_server_error_ch.1.lock().await.try_recv().unwrap();
    assert_eq!(error.to_string(), "invalid argument");
    assert!(server.listener.lock().as_ref().unwrap().ctx_done_ch.is_cancelled());
}

#[tokio::test]
async fn the_default_startup_listener_signals_an_occupied_address() {
    let app = fresh_app();
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = occupied.local_addr().unwrap();
    let server = Arc::new(xhttp::new_server(vec![address.to_string()]));

    serve_http(app, server.clone(), &xhttp::TcpListenerFactory).await;

    let error = app.life.http_server_error_ch.1.lock().await.try_recv().unwrap();
    assert_eq!(error.to_string(), "no available interface found");
    assert!(server.listener.lock().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_registers_the_management_surfaces_on_the_configured_listener() {
    let mut environment = Environment::lock();
    super::boot_that::unconfigured(&mut environment);
    environment.remove("S3LITE_ADMIN_ADDRESS");
    environment.remove("S3LITE_CONSOLE_DIR");
    let restart = || Ok(());

    for separate_admin in [false, true] {
        let directory = TempDir::new("boot-listeners");
        let app = fresh_app();
        let certs = directory.join("certs");
        std::fs::create_dir(&certs).unwrap();
        if separate_admin {
            std::fs::write(directory.join("certs/public.crt"), include_bytes!("../../../../tests/fixtures/public.crt")).unwrap();
            std::fs::write(directory.join("certs/private.key"), include_bytes!("../../../../tests/fixtures/private.key")).unwrap();
        }
        std::fs::create_dir(directory.join("console")).unwrap();
        std::fs::write(directory.join("console/index.html"), b"<html></html>").unwrap();
        let admin = if separate_admin { "--admin-address 127.0.0.1:19140" } else { "" };
        let args = super::boot_that::server_arguments(&format!(
            "server --address 127.0.0.1:0 {admin} --certs-dir {certs} --console-dir {} {}",
            directory.join("console"), directory.join("drive"),
        ));
        let handles = RootHandles::new(restart);
        let runner = build_with_listener(app, &args, &handles, &ListenerFailure::AllAddresses).await
            .unwrap_or_else(|error| panic!("{error:#}"));
        assert!(std::ptr::eq(runner.app, app));
        assert!(app.infra.grid_start.is_cancelled() && app.infra.lock_grid_start.is_cancelled());
        assert!(app.infra.grid.load_full().is_some() && app.infra.lock_grid.load_full().is_some());

        {
            let server = new_http_server_of(&app.infra, &app.life).unwrap();
            let primary = server.http_server.lock();
            assert!(primary.front.is_some());
            assert_eq!(primary.tls_config.is_some(), separate_admin);
            assert_eq!(primary.surfaces.iter().any(|surface| surface.name == "admin"), !separate_admin);
            assert_eq!(primary.surfaces.iter().any(|surface| surface.name == "console"), !separate_admin);
            (primary.error_log.as_ref().unwrap())("connection closed while reading headers");
        }

        let expected_failures = if separate_admin { 2 } else { 1 };
        let mut errors = app.life.http_server_error_ch.1.lock().await;
        for _ in 0..expected_failures {
            let error = tokio::time::timeout(Duration::from_secs(2), errors.recv()).await.unwrap().unwrap();
            assert_eq!(error.to_string(), "no available interface found");
        }
        assert!(errors.try_recv().is_err());
    }
}
